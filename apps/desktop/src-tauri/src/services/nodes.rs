//! 节点测速。只在登记任务时依次取得连接锁、订阅锁和测速锁。
//! 运行与收尾不再申请前两把锁，断开或切换订阅可以在锁内取消并等到进程退出。

mod cache;
mod temporary;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::{stream, StreamExt};
use labvpn_core::{
    config::{defaults, AppConfig, NodeSelectionMode, SubscriptionConfig},
    rules::names,
    subscription::{prepare, Catalog},
};
use tokio::sync::watch;

use super::{core_bin, mihomo_api::MihomoApi, orchestrator};
use crate::dto::{
    NodeDelayEvent, NodeStatus, OperationResult, SubscriptionNode, SubscriptionNodes,
};
use crate::error::{CmdResult, CommandError};
use crate::events;
use crate::paths::AppPaths;
use crate::state::AppState;

pub(crate) use temporary::recover;

const CONCURRENCY: usize = 12;
const BUDGET: Duration = Duration::from_secs(120);

/// 全局只允许一个批次，进度快照不持有进程或任何凭据。
pub struct Tests {
    // 锁保护整个批次，结束时把收尾失败同步给等待中的取消命令。
    running: tokio::sync::Mutex<Option<CommandError>>,
    generation: watch::Sender<u64>,
    progress: Mutex<Option<SubscriptionNodes>>,
}

/// 调用任务被直接丢弃时，也不能在节点页留下“测速中”。
struct ProgressGuard<'a>(&'a Tests);

impl Drop for ProgressGuard<'_> {
    fn drop(&mut self) {
        *self.0.progress() = None;
    }
}

impl Default for Tests {
    fn default() -> Self {
        Self {
            running: Default::default(),
            generation: watch::channel(0).0,
            progress: Mutex::new(None),
        }
    }
}

impl Tests {
    pub(super) fn cancel(&self) {
        self.generation.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// 等待已登记的测速结束，不能在持有测速锁时调用。
    pub(crate) async fn wait_cancelled(&self) {
        self.cancel();
        drop(self.running.lock().await);
    }

    pub(crate) async fn cancel_test(&self) -> CmdResult<()> {
        self.cancel();
        if let Some(error) = self.running.lock().await.take() {
            return Err(error);
        }
        Ok(())
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Option<SubscriptionNodes>> {
        self.progress.lock().unwrap_or_else(|err| err.into_inner())
    }
}

/// 订阅更新后立即丢弃已经不存在的节点，避免同名节点以后重新出现时复活旧延迟。
pub(super) fn prune(
    paths: &AppPaths,
    sub: &SubscriptionConfig,
    catalog: &Catalog,
) -> CmdResult<()> {
    let path = cache::path(paths, sub)?;
    if path.exists() {
        cache::save(&path, &cache::read(Some(&path), catalog))?;
    }
    Ok(())
}

fn catalog(paths: &AppPaths, config: &AppConfig) -> CmdResult<Catalog> {
    if config.subscription.url.trim().is_empty() || !paths.profile_file.exists() {
        return Ok(Catalog::default());
    }
    let yaml = std::fs::read_to_string(&paths.profile_file)?;
    let profile = prepare(&yaml)?;
    Ok(Catalog::from_profile(&profile)?)
}

fn snapshot(
    paths: &AppPaths,
    config: &AppConfig,
    catalog: &Catalog,
) -> CmdResult<SubscriptionNodes> {
    let sub = &config.subscription;
    let has_sub = !sub.url.trim().is_empty();
    let path = has_sub.then(|| cache::path(paths, sub)).transpose()?;
    let nodes = cache::read(path.as_deref(), catalog);
    let mode = config.node_selection.mode;
    let current = config.node_selection.selected.clone().filter(|name| {
        mode == NodeSelectionMode::Manual && nodes.iter().any(|node| node.name == *name)
    });
    let last_tested_at = nodes.iter().filter_map(|n| n.tested_at.clone()).max();
    Ok(SubscriptionNodes {
        subscription_id: sub.active_id.clone().filter(|_| has_sub),
        nodes,
        notices: catalog.notices.clone(),
        mode,
        current,
        testing: false,
        last_tested_at,
    })
}

async fn set_current(api: Option<&MihomoApi>, result: &mut SubscriptionNodes) {
    if let Some(api) = api.filter(|_| !result.nodes.is_empty()) {
        let group = if result.mode == NodeSelectionMode::Auto {
            names::GROUP_AUTO
        } else {
            names::GROUP_PROXY
        };
        result.current = api
            .current(group)
            .await
            .filter(|name| result.nodes.iter().any(|node| node.name == *name));
    }
}

/// 只读活动缓存和运行中的选组，不下载订阅。
pub async fn get(state: &AppState) -> CmdResult<SubscriptionNodes> {
    let mut result = {
        let _profile = state.subscription_operation.lock().await;
        let config = state.config_snapshot();
        let progress = state.nodes.progress().clone();
        if let Some(mut current) = progress {
            current.mode = config.node_selection.mode;
            current.current = config
                .node_selection
                .selected
                .filter(|_| current.mode == NodeSelectionMode::Manual);
            current
        } else {
            snapshot(&state.paths, &config, &catalog(&state.paths, &config)?)?
        }
    };
    set_current(state.engine.api().await.as_ref(), &mut result).await;
    Ok(result)
}

/// 托盘和高级设置的总出口选择也要同步节点页。其他代理组维持原有临时切换行为。
pub(crate) async fn select_group(
    state: &AppState,
    group: &str,
    name: String,
) -> CmdResult<OperationResult> {
    if group == names::GROUP_PROXY && name != names::DIRECT {
        return select(state, (name != names::GROUP_AUTO).then_some(name)).await;
    }
    state.engine.select_proxy(group, &name).await?;
    state.logs.info("engine", "已切换代理组");
    Ok(OperationResult::ok("已切换代理组 / Proxy group updated"))
}

/// 热切换成功才写回配置，避免界面显示未生效的选择。
pub async fn select(state: &AppState, name: Option<String>) -> CmdResult<OperationResult> {
    let cancel = &state.disconnect_epoch;
    let epoch = cancel.current();
    let _operation = state.connection_operation.lock().await;
    let _profile = cancel
        .until(epoch, state.subscription_operation.lock())
        .await?;
    let mut config = state.config_snapshot();
    if let Some(name) = &name {
        if !catalog(&state.paths, &config)?
            .nodes
            .iter()
            .any(|(n, _)| n == name)
        {
            return Err(CommandError::new(
                "nodes",
                "节点不在当前订阅中 / Unknown subscription node",
            ));
        }
    }
    let next = name.as_deref().unwrap_or(names::GROUP_AUTO);
    let live = state.engine.is_running().await;
    if live {
        cancel
            .until(epoch, state.engine.select_proxy(names::GROUP_PROXY, next))
            .await??;
    }
    let previous = config
        .node_selection
        .selected
        .take()
        .filter(|_| config.node_selection.mode == NodeSelectionMode::Manual);
    let manual = name.is_some();
    config.node_selection.mode = if manual {
        NodeSelectionMode::Manual
    } else {
        NodeSelectionMode::Auto
    };
    config.node_selection.selected = name;
    if let Err(err) = state.save_config(config) {
        if live {
            let _ = state
                .engine
                .select_proxy(
                    names::GROUP_PROXY,
                    previous.as_deref().unwrap_or(names::GROUP_AUTO),
                )
                .await;
        }
        return Err(err);
    }
    let message = if manual {
        "已固定节点 / Node selected"
    } else {
        "已切回自动选择 / Automatic selection enabled"
    };
    state.logs.info("nodes", message);
    Ok(OperationResult::ok(message))
}

fn selection(nodes: &[SubscriptionNode], names: Option<Vec<String>>) -> Vec<(usize, String)> {
    let wanted = names.map(|list| list.into_iter().collect::<HashSet<_>>());
    nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| wanted.as_ref().is_none_or(|set| set.contains(&n.name)))
        .map(|(i, n)| (i, n.name.clone()))
        .collect()
}

/// 订阅切换、重复请求和取消都有确定的归属；只持久化已完成的结果。
pub async fn test(state: &AppState, names: Option<Vec<String>>) -> CmdResult<SubscriptionNodes> {
    let epoch = state.disconnect_epoch.current();
    let mut cancel = state.nodes.generation.subscribe();
    let initial = *cancel.borrow();
    let operation = state.connection_operation.lock().await;
    orchestrator::check_epoch(state, epoch)?;
    let profile = state
        .disconnect_epoch
        .until(epoch, state.subscription_operation.lock())
        .await?;
    let mut completion = state
        .nodes
        .running
        .try_lock()
        .map_err(|_| CommandError::new("nodes", "正在测速 / A node test is already running"))?;
    *completion = None;
    let config = state.config_snapshot();
    let catalog = catalog(&state.paths, &config)?;
    let mut result = snapshot(&state.paths, &config, &catalog)?;
    let targets = selection(&result.nodes, names);
    let api = state.engine.forwarding().await.map(|(api, _)| api);
    if targets.is_empty() || cancel.has_changed().unwrap_or(true) {
        drop(completion);
        drop(profile);
        drop(operation);
        if !cancel.has_changed().unwrap_or(true) {
            set_current(api.as_ref(), &mut result).await;
        }
        return Ok(result);
    }
    let path = cache::path(&state.paths, &config.subscription)?;
    let mut pending = result.clone();
    pending.testing = true;
    for (index, _) in &targets {
        pending.nodes[*index].status = NodeStatus::Testing;
        pending.nodes[*index].delay = None;
    }
    *state.nodes.progress() = Some(pending);
    let progress = ProgressGuard(&state.nodes);
    drop(profile);
    drop(operation);
    state.logs.info(
        "nodes",
        format!(
            "开始测速，共 {} 个节点，使用现有连接={}",
            targets.len(),
            api.is_some()
        ),
    );
    let run = run(
        state,
        &catalog,
        api.as_ref(),
        &config,
        targets,
        &mut result,
        &mut cancel,
    )
    .await;
    let saved = cache::save(&path, &result.nodes);
    drop(progress);
    *completion = run
        .as_ref()
        .err()
        .filter(|e| e.code == "cleanup")
        .cloned()
        .or_else(|| saved.as_ref().err().cloned());
    state.logs.info(
        "nodes",
        if run.is_err() || saved.is_err() {
            "测速或结果保存未完成"
        } else if *cancel.borrow() != initial {
            "已停止测速，保留完成的结果"
        } else {
            "测速完成"
        },
    );
    run?;
    saved?;
    let selection = state.config_snapshot().node_selection;
    result.mode = selection.mode;
    result.current = selection
        .selected
        .filter(|_| selection.mode == NodeSelectionMode::Manual);
    if *cancel.borrow() == initial {
        tokio::select! {
            _ = cancel.changed() => {}
            _ = set_current(api.as_ref(), &mut result) => {}
        }
    }
    Ok(result)
}

async fn run(
    state: &AppState,
    catalog: &Catalog,
    live: Option<&MihomoApi>,
    config: &AppConfig,
    targets: Vec<(usize, String)>,
    result: &mut SubscriptionNodes,
    cancel: &mut watch::Receiver<u64>,
) -> CmdResult<()> {
    let url = config.node_selection.test_url.trim();
    let url = if url.is_empty() {
        defaults::NODE_TEST_URL
    } else {
        url
    };
    let mut temporary = None;
    if live.is_none() {
        let binary = core_bin::resolve_core(&state.app, &state.paths)
            .path
            .ok_or_else(|| {
                CommandError::new("nodes", "找不到测速程序 / Node test binary missing")
            })?;
        recover(&state.paths, Some(&binary)).await?;
        let interface = if catalog.only_loopback() {
            None
        } else {
            tokio::select! {
                biased;
                _ = cancel.changed() => return Ok(()),
                value = tokio::task::spawn_blocking(orchestrator::detect_outbound_interface) => value.ok().flatten(),
            }
        };
        if cancel.has_changed().unwrap_or(true) {
            return Ok(());
        }
        state.logs.info(
            "nodes",
            format!("启动临时测速程序，绑定物理网卡={}", interface.is_some()),
        );
        temporary = Some(
            temporary::Temporary::start(
                state.paths.data_dir.join("node-test"),
                &binary,
                catalog,
                interface.as_deref(),
                &config.routing.dns,
            )
            .await?,
        );
    }
    let job = async {
        let api = match &mut temporary {
            Some(core) => {
                core.ready().await?;
                &core.api
            }
            None => live.ok_or_else(CommandError::cancelled)?,
        };
        state.logs.info("nodes", "测速接口就绪，开始逐个测量");
        measure(
            api,
            url,
            live.is_some(),
            targets,
            |index, done, total, delay| {
                let node = &mut result.nodes[index];
                node.status = delay.err().unwrap_or(NodeStatus::Ok);
                node.delay = delay.ok();
                node.tested_at =
                    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
                result.last_tested_at.clone_from(&node.tested_at);
                if let Some(snapshot) = state.nodes.progress().as_mut() {
                    snapshot.nodes[index] = node.clone();
                    snapshot.last_tested_at.clone_from(&node.tested_at);
                }
                events::emit(
                    &state.app,
                    events::NODE_DELAY,
                    NodeDelayEvent {
                        subscription_id: result.subscription_id.clone(),
                        node: node.clone(),
                        done,
                        total,
                    },
                );
                if done % 20 == 0 || done == total {
                    state.logs.info("nodes", format!("测速进度 {done}/{total}"));
                }
            },
        )
        .await;
        Ok(())
    };
    let outcome = tokio::select! {
        biased;
        _ = cancel.changed() => Ok(()),
        value = job => value,
    };
    if let Some(core) = temporary {
        core.stop().await?;
        state.logs.info("nodes", "临时测速程序已退出");
    }
    outcome
}

async fn measure(
    api: &MihomoApi,
    url: &str,
    provider: bool,
    targets: Vec<(usize, String)>,
    mut publish: impl FnMut(usize, usize, usize, Result<u32, NodeStatus>),
) {
    let total = targets.len();
    let mut remaining: std::collections::BTreeSet<_> = targets.iter().map(|(i, _)| *i).collect();
    let mut pending = stream::iter(targets)
        .map(|(i, name)| async move { (i, api.node_delay(&name, url, provider).await) })
        .buffer_unordered(CONCURRENCY);
    let deadline = tokio::time::Instant::now() + BUDGET;
    let mut done = 0;
    while let Ok(Some((i, value))) = tokio::time::timeout_at(deadline, pending.next()).await {
        remaining.remove(&i);
        done += 1;
        publish(i, done, total, value);
    }
    for i in remaining {
        done += 1;
        publish(i, done, total, Err(NodeStatus::Timeout));
    }
}

#[cfg(test)]
mod tests;
