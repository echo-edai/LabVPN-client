//! 编排层：把配置、校园网检测、校内 VPN、代理核心、系统代理串成一次「连接」。

use labvpn_core::config::{
    secret_keys, AppConfig, CampusVpnConfig, IssueLevel, NodeSelectionMode, SshAuth,
};
use labvpn_core::generator::{self, ProfileSource, RuntimeContext, SshRuntime};
use labvpn_core::rules::names;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::dto::{EngineStatus, OperationResult, VpnStatus};
use crate::error::{CmdResult, CommandError};
use crate::events;
use crate::platform;
use crate::services::config as config_service;
use crate::services::core_bin;
use crate::services::engine::{EngineMode, StartRequest};
use crate::services::vpn::LiveSession;
use crate::services::{campus, dual, helper, subscription};
use crate::state::AppState;

/// 连接结果。
pub struct ConnectResult {
    /// 引擎状态
    pub engine: EngineStatus,
    /// 校内 VPN 状态
    pub vpn: VpnStatus,
    /// 同济第二条连接。
    pub tongji: Option<VpnStatus>,
    /// 运行模式（tun / systemProxy）
    pub mode: String,
    /// 警告
    pub warnings: Vec<String>,
}

struct BuiltRuntime {
    context: RuntimeContext,
    assets: Vec<(String, String)>,
    warnings: Vec<String>,
}

/// 连接：检测校园网 → 启动 VPN（必要时）→ 生成配置 → 启动核心 → 切换分组 → 系统代理。
pub async fn connect(state: &AppState) -> CmdResult<ConnectResult> {
    let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    start_locked(state, epoch_before).await
}

pub(crate) fn check_epoch(state: &AppState, epoch: u64) -> CmdResult<()> {
    if state.exiting.load(Ordering::Acquire)
        || state.disconnect_epoch.load(Ordering::Acquire) != epoch
    {
        return Err(CommandError::cancelled());
    }
    if !state.startup_ready.load(Ordering::Acquire) {
        return Err(CommandError::new(
            "lifecycle",
            "正在清理，请稍后再试 / Cleanup is still in progress",
        ));
    }
    Ok(())
}

async fn start_locked(state: &AppState, epoch_before: u64) -> CmdResult<ConnectResult> {
    if !state.startup_ready.load(Ordering::Acquire) || state.exiting.load(Ordering::Acquire) {
        let detail = state
            .startup_error
            .read()
            .ok()
            .and_then(|guard| guard.clone());
        let mut err = CommandError::new("lifecycle", "正在恢复启动环境或退出，请稍后再试");
        if let Some(detail) = detail {
            err = err.with_detail(detail);
        }
        return Err(err);
    }
    if state.disconnect_epoch.load(Ordering::Acquire) != epoch_before {
        return Err(CommandError::cancelled());
    }
    state.vpn.allow_sign_in();
    state.tongji.allow_sign_in();
    let result = connect_locked(state, true, epoch_before).await;
    let still_current = !state.exiting.load(Ordering::Acquire)
        && state.disconnect_epoch.load(Ordering::Acquire) == epoch_before;
    state
        .connection_requested
        .store(result.is_ok() && still_current, Ordering::Release);
    if result.is_err() || !still_current {
        cleanup_locked(state, false, false).await?;
    }
    if !still_current {
        return Err(CommandError::cancelled());
    }
    result
}

async fn connect_locked(
    state: &AppState,
    interactive: bool,
    expected_epoch: u64,
) -> CmdResult<ConnectResult> {
    let result = connect_steps(state, interactive, expected_epoch).await;
    if result.is_err() {
        state.engine.stop_connecting().await;
    }
    result
}

async fn connect_steps(
    state: &AppState,
    interactive: bool,
    expected_epoch: u64,
) -> CmdResult<ConnectResult> {
    state.nodes.wait_cancelled().await;
    let mut config = state.config_snapshot();
    if state.engine.is_running().await {
        check_epoch(state, expected_epoch)?;
        let engine = state.engine.status().await;
        if engine.state == "error" {
            return Err(CommandError::new(
                "engine",
                engine
                    .last_error
                    .unwrap_or_else(|| "请先安全断开并恢复 / Safe disconnect is required".into()),
            ));
        }
        let on_campus = if config.campus_vpn.auto_detect_campus {
            let status = campus::detect(state).await;
            state.set_last_campus(status.clone()).await;
            events::emit(&state.app, events::CAMPUS_STATUS, status.clone());
            status.on_campus
        } else {
            state
                .last_campus()
                .await
                .map(|status| status.on_campus)
                .unwrap_or(false)
        };
        let skip_vpn = config.campus_vpn.skip_when_on_campus && on_campus;
        let vpn = state.vpn.status(&config.campus_vpn).await;
        let tongji = dual::status(state, &config).await;
        if (!skip_vpn && config.campus_vpn.enabled && !dual::ready(&vpn))
            || tongji.as_ref().is_some_and(|second| !dual::ready(second))
            || (tongji.is_none() && state.tongji.active().await)
        {
            state.logs.info(
                "orchestrator",
                "代理核心已运行但校内 VPN 未就绪，重建连接以启用校内 VPN",
            );
            let stopped = stop_core(state).await;
            if stopped.state == "error" {
                return Err(CommandError::new(
                    "engine",
                    stopped
                        .last_error
                        .unwrap_or_else(|| "核心停止未确认 / Core stop was not confirmed".into()),
                ));
            }
        } else {
            return Ok(ConnectResult {
                mode: engine.mode.clone().unwrap_or_default(),
                warnings: engine.warnings.clone(),
                engine,
                vpn,
                tongji,
            });
        }
    }
    check_epoch(state, expected_epoch)?;
    dual::prepare(state, &config).await;
    prepare_vpn(state, &config.campus_vpn).await;
    let (updated, mut warnings) = super::ports::prepare(state, false).await?;
    config = updated;
    let errors: Vec<String> = config
        .validate()
        .into_iter()
        .filter(|issue| issue.level == IssueLevel::Error)
        .map(|issue| format!("{}：{}", issue.field, issue.message))
        .collect();
    if !errors.is_empty() {
        return Err(
            CommandError::new("config", "配置不完整，无法连接").with_detail(errors.join("；"))
        );
    }
    state.engine.begin_connecting().await;

    // 0) 清理上次异常退出遗留的核心（避免端口被自己的旧进程占用）
    super::engine::cleanup_stale_core(
        &state.paths.core_dir,
        core_bin::resolve_core(&state.app, &state.paths)
            .path
            .as_deref(),
    )
    .await?;

    // 1) 校园网检测
    let campus_status = if config.campus_vpn.auto_detect_campus {
        campus::detect(state).await
    } else {
        campus::fallback_status()
    };
    state.set_last_campus(campus_status.clone()).await;
    events::emit(&state.app, events::CAMPUS_STATUS, campus_status.clone());
    let on_campus = campus_status.on_campus;
    let skip_vpn = config.campus_vpn.skip_when_on_campus && on_campus;

    // 2) 先核验固定入口，端口冲突时不要发起新的校内 VPN 登录。
    check_epoch(state, expected_epoch)?;
    let want_tun = config.engine.tun.enabled;
    let (helper_port, helper_token, helper_ready) =
        helper_readiness(state, want_tun, interactive, &mut warnings).await;
    let mode = if helper_ready {
        EngineMode::Tun
    } else {
        EngineMode::SystemProxy
    };
    // 按需启动的平台没有可安装的服务，原因已在授权失败时给出。
    if want_tun && !helper_ready && !helper::ON_DEMAND {
        warnings.push(
            "TUN 模式需要安装特权 helper（设置页可一键安装）。当前已回退系统代理模式".to_string(),
        );
    }

    // 先确认自己的旧核心退出，再按实际运行权限探测端口。
    if mode == EngineMode::Tun {
        helper::stop_core(helper_port, &helper_token).await?;
    }
    let (controller, port_warnings) = super::ports::choose(
        config.engine.mixed_port,
        config.engine.controller_port,
        config
            .campus_vpn
            .enabled
            .then_some(config.campus_vpn.socks_port),
        config
            .campus_vpn
            .enabled
            .then_some(
                config
                    .campus_vpn
                    .port_forwarding
                    .as_ref()
                    .and_then(|forward| forward.bind_port()),
            )
            .flatten(),
        config.dual_campus().then_some(config.tongji_vpn.socks_port),
        mode == EngineMode::Tun,
    )
    .await?;
    if controller != config.engine.controller_port {
        let _profile = state.subscription_operation.lock().await;
        let mut saved = state.config_snapshot();
        // 用户可能在授权期间改过设置，不覆盖更新的选择。
        if saved.engine.controller_port == config.engine.controller_port {
            saved.engine.controller_port = controller;
            state.save_config(saved)?;
        }
        config.engine.controller_port = controller;
    }
    warnings.extend(port_warnings);

    // 3) 仅连接参数或凭据变化才重新登录，避免无关设置打断校内 SSH。
    check_epoch(state, expected_epoch)?;
    let vpn_status = if !config.campus_vpn.enabled {
        state.vpn.stop(&config.campus_vpn).await
    } else if skip_vpn {
        state
            .logs
            .info("orchestrator", "检测到校园网：跳过 VPN 连接");
        state.vpn.stop(&config.campus_vpn).await
    } else {
        match state
            .vpn
            .start(
                &config.campus_vpn,
                &state.secrets,
                &state.paths,
                interactive,
            )
            .await
        {
            Ok(status) => status,
            Err(err) if err.code == "cleanup" => return Err(err),
            Err(_) => state.vpn.status(&config.campus_vpn).await,
        }
    };

    // 用户取消复旦认证时不能继续触发第二次登录。
    check_epoch(state, expected_epoch)?;
    let tongji = dual::start(state, &config, interactive).await?;
    // 4) 运行时上下文 + 生成配置
    check_epoch(state, expected_epoch)?;
    let built = build_runtime(state, &config, on_campus, mode == EngineMode::Tun).await?;
    warnings.extend(built.warnings.clone());
    let generated = generator::generate(&config, &built.context)?;
    warnings.extend(generated.warnings.clone());

    // 5) 启动核心
    let resolved = core_bin::resolve_core(&state.app, &state.paths);
    let controller_secret = built.context.controller_secret.clone();
    check_epoch(state, expected_epoch)?;
    let request = StartRequest {
        generated,
        imported_profile: config.routing.imported_rules.clone(),
        mode,
        core_path: resolved.path,
        workdir: if mode == EngineMode::Tun {
            state.paths.helper_workdir.clone()
        } else {
            state.paths.core_dir.clone()
        },
        config_path: state.paths.core_config.clone(),
        helper_port,
        helper_token,
        controller_secret,
        controller_port: config.engine.controller_port,
        mixed_port: config.engine.mixed_port,
        assets: built.assets,
        epoch: expected_epoch,
    };
    let started = state.engine.start(request).await?;
    for warning in started.warnings {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    if !config.ui.setup_completed {
        let _profiles = state.subscription_operation.lock().await;
        let mut updated = state.config_snapshot();
        updated.ui.setup_completed = true;
        if let Err(err) = state.save_config(updated) {
            state
                .logs
                .warn("orchestrator", format!("写入首次配置完成标记失败：{err}"));
        }
    }

    // 6) 校内分组热切换（不重启核心）
    if tongji.is_some() {
        if let Err(err) = dual::select_tongji(state, built.context.tongji_running).await {
            warnings.push(format!(
                "同济组切换失败 / Tongji route switch failed: {err}"
            ));
        }
    }
    let primary = if !skip_vpn && config.campus_vpn.enabled && !built.context.vpn_running {
        dual::unavailable(state, &config).await
    } else {
        state
            .engine
            .apply_campus_target(skip_vpn || !config.campus_vpn.enabled)
            .await
    };
    if let Err(err) = primary {
        warnings.push(format!(
            "校内组切换失败 / Campus route switch failed: {err}"
        ));
    }

    // 6.4) 自动模式：显式把总出口切到自动测速组，避免 mihomo 缓存选择残留
    if config.subscription.enabled && config.node_selection.mode == NodeSelectionMode::Auto {
        if let Err(err) = state
            .engine
            .select_proxy(names::GROUP_PROXY, names::GROUP_AUTO)
            .await
        {
            warnings.push(format!("设置自动选点失败：{err}"));
        }
    }

    // 6.5) 手动固定节点：热切换到用户指定节点（自动模式由 mihomo url-test 按自定义间隔测速）
    if config.subscription.enabled && config.node_selection.mode == NodeSelectionMode::Manual {
        let selected = config
            .node_selection
            .selected
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let Some(name) = selected {
            match state.engine.select_proxy(names::GROUP_PROXY, name).await {
                Ok(()) => state.logs.info("engine", "已应用手动选择的节点"),
                Err(err) => {
                    warnings.push(format!("切换代理节点失败 / Could not select node: {err}"))
                }
            }
        }
    }

    // 7) 系统代理
    if mode == EngineMode::SystemProxy && config.engine.system_proxy {
        if let Err(err) =
            crate::services::proxy_lease::acquire(&state.paths.data_dir, config.engine.mixed_port)
        {
            warnings.push(format!("设置系统代理失败：{err}"));
        }
    } else {
        let _ = crate::services::proxy_lease::restore(&state.paths.data_dir);
    }
    warnings.extend(platform::proxy_warnings());
    let engine_status = state.engine.set_warnings(warnings.clone()).await;

    state.logs.info(
        "orchestrator",
        format!(
            "连接完成：mode={} 校内={} vpn={} mixed-port={}",
            mode.as_str(),
            on_campus,
            vpn_status.state,
            config.engine.mixed_port
        ),
    );
    Ok(ConnectResult {
        engine: engine_status,
        vpn: vpn_status,
        tongji,
        mode: mode.as_str().to_string(),
        warnings,
    })
}

/// 等连接锁之前先中断认证；后到的断开可以取消一个正在清理的重连。
async fn interrupt(state: &AppState) -> (u64, tokio::sync::MutexGuard<'_, ()>) {
    let epoch = state
        .disconnect_epoch
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    state.connection_requested.store(false, Ordering::Release);
    let _cancel = (state.vpn.cancel_inflight(), state.tongji.cancel_inflight());
    state.nodes.cancel();
    let lock = state.connection_operation.lock().await;
    state.connection_requested.store(false, Ordering::Release);
    (epoch, lock)
}

/// 断开，返回时所有本程序的监听器都已释放。
pub async fn disconnect(state: &AppState) -> CmdResult<EngineStatus> {
    let (_, _operation) = interrupt(state).await;
    cleanup_locked(state, false, !state.startup_ready.load(Ordering::Acquire)).await
}

/// 重连全程持有同一把锁，不让监控在两步之间抢先重建。
pub async fn restart(state: &AppState) -> CmdResult<ConnectResult> {
    let (epoch, _operation) = interrupt(state).await;
    let keep = helper::ON_DEMAND && state.config_snapshot().engine.tun.enabled;
    cleanup_locked(state, keep, !state.startup_ready.load(Ordering::Acquire)).await?;
    if let Err(err) = check_epoch(state, epoch) {
        helper::close_temporary(state).await?;
        return Err(err);
    }
    start_locked(state, epoch).await
}

/// 显式修复入口端口，不发起连接。
pub async fn repair_ports(state: &AppState) -> CmdResult<OperationResult> {
    let epoch = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    check_epoch(state, epoch)?;
    let (_, notices) = super::ports::prepare(state, true).await?;
    let mut result = OperationResult::ok(if notices.is_empty() {
        "端口可用 / Ports available"
    } else {
        "已修复并保存端口 / Ports repaired and saved"
    });
    result.detail = (!notices.is_empty()).then(|| notices.join("\n"));
    Ok(result)
}

/// 启动、断开、退出与重连共享，任何一步失败也要继续回收其他资源。
pub(super) async fn cleanup_locked(
    state: &AppState,
    keep_helper: bool,
    recovering: bool,
) -> CmdResult<EngineStatus> {
    state.connection_requested.store(false, Ordering::Release);
    let mut errors = vec![];
    for attempt in 1..=2 {
        errors.clear();
        state.logs.info(
            "cleanup",
            format!("第 {attempt} 轮，停止测速并恢复系统代理"),
        );
        let status = stop_core(state).await;
        if let Some(err) = &status.last_error {
            errors.push(err.clone());
        }
        let config = state.config_snapshot();
        state
            .logs
            .info("cleanup", "停止两校连接，核实进程和监听端口");
        let stopped = dual::stop_all(state, &config).await;
        if let Some(err) = &stopped.last_error {
            errors.push(err.clone());
        }
        if let Err(err) = super::proxy_lease::restore(&state.paths.data_dir) {
            errors.push(err.to_string());
        }
        if recovering {
            if let Err(err) = super::startup::stop_previous_helper(state).await {
                errors.push(err.to_string());
            }
        }
        if !keep_helper && status.last_error.is_none() {
            if let Err(err) = helper::close_temporary(state).await {
                errors.push(err.to_string());
            }
        }
        super::startup::sweep(state, status.last_error.is_none(), &mut errors).await;
        if errors.is_empty() {
            if let Ok(mut last) = state.startup_error.write() {
                *last = None;
            }
            state.startup_ready.store(true, Ordering::Release);
            state
                .logs
                .info("cleanup", "已确认后台进程退出、端口释放和系统代理恢复");
            return Ok(status);
        }
        state.logs.warn(
            "cleanup",
            format!("第 {attempt} 轮仍有 {} 项未确认", errors.len()),
        );
    }
    state.startup_ready.store(false, Ordering::Release);
    let detail = errors.join(" | ");
    if let Ok(mut last) = state.startup_error.write() {
        *last = Some(detail.clone());
    }
    Err(super::child::cleanup_error(detail))
}

async fn stop_core(state: &AppState) -> EngineStatus {
    state.nodes.wait_cancelled().await;
    // 先恢复路由入口，再关闭监听端口，缩短断网窗口。
    if let Err(err) = crate::services::proxy_lease::restore(&state.paths.data_dir) {
        state
            .logs
            .warn("orchestrator", format!("恢复系统代理失败：{err}"));
    }
    state.engine.stop().await
}

/// 配置变更后应用（运行中则重启核心）。
pub async fn apply_config(state: &AppState) -> CmdResult<Option<ConnectResult>> {
    let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    if state.exiting.load(Ordering::Acquire)
        || state.disconnect_epoch.load(Ordering::Acquire) != epoch_before
    {
        return Err(CommandError::cancelled());
    }
    let running = state.engine.is_running().await;
    if running {
        // 重建核心会断开其 TCP 流，但保留 fdu-connect，避免无关的重新登录。
        let stopped = stop_core(state).await;
        if stopped.state == "error" {
            return Err(CommandError::new(
                "engine",
                stopped
                    .last_error
                    .unwrap_or_else(|| "核心停止未确认 / Core stop was not confirmed".into()),
            ));
        }
        match connect_locked(state, true, epoch_before).await {
            Ok(result) => {
                let still_current = !state.exiting.load(Ordering::Acquire)
                    && state.disconnect_epoch.load(Ordering::Acquire) == epoch_before;
                if !still_current {
                    cleanup_locked(state, false, false).await?;
                    return Err(CommandError::cancelled());
                }
                Ok(Some(result))
            }
            Err(err) => {
                cleanup_locked(state, false, false).await?;
                Err(err)
            }
        }
    } else {
        Ok(None)
    }
}

async fn prepare_vpn(state: &AppState, config: &CampusVpnConfig) {
    let credentials_changed = state.vpn_credentials_changed.swap(false, Ordering::AcqRel);
    if credentials_changed || state.vpn.configuration_changed(config).await {
        state.vpn.stop(config).await;
    }
}

/// 系统代理只能指向活跃核心，关闭前校验当前回环端口。
pub async fn set_system_proxy(state: &AppState, enabled: bool) -> CmdResult<OperationResult> {
    let _operation = state.connection_operation.lock().await;
    let runtime = state.engine.status().await;
    if enabled && (!runtime.running || !state.engine.core_alive().await) {
        return Err(CommandError::new(
            "systemProxy",
            "请先启动代理核心，避免系统代理指向未监听的端口",
        ));
    }
    let result = if enabled {
        crate::services::proxy_lease::acquire(&state.paths.data_dir, runtime.mixed_port)
    } else {
        crate::services::proxy_lease::restore(&state.paths.data_dir)
    };
    result.map_err(|err| CommandError::new("systemProxy", err))?;
    Ok(OperationResult::ok(if enabled {
        "系统代理已开启"
    } else {
        "已恢复 LabVPN 接管前的系统代理设置"
    }))
}

/// 独立启动校园 VPN，也与总开关和自动恢复串行。
pub async fn start_vpn(state: &AppState) -> CmdResult<VpnStatus> {
    let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    state.vpn.allow_sign_in();
    state.tongji.allow_sign_in();
    check_epoch(state, epoch_before)?;
    let (config, _) = super::ports::prepare(state, false).await?;
    if config.campus_vpn.enabled {
        validate_campus_ports(state, &config).await?;
    }
    let was_running = state.engine.is_running().await;
    if was_running {
        let stopped = stop_core(state).await;
        if stopped.state == "error" {
            return Err(CommandError::new(
                "engine",
                stopped
                    .last_error
                    .unwrap_or_else(|| "核心停止未确认 / Core stop was not confirmed".into()),
            ));
        }
    }
    if state.exiting.load(Ordering::Acquire)
        || state.disconnect_epoch.load(Ordering::Acquire) != epoch_before
    {
        return Err(CommandError::cancelled());
    }
    if was_running {
        return Ok(connect_locked(state, true, epoch_before).await?.vpn);
    }
    dual::prepare(state, &config).await;
    prepare_vpn(state, &config.campus_vpn).await;
    let status = state
        .vpn
        .start(&config.campus_vpn, &state.secrets, &state.paths, true)
        .await;
    if state.disconnect_epoch.load(Ordering::Acquire) == epoch_before
        && !state.exiting.load(Ordering::Acquire)
    {
        dual::start(state, &config, true).await?;
    }
    status
}

/// 托管或端口复用测试，必要时暂时停止核心避免 TUN/系统代理劫持校园登录流量。
pub async fn test_vpn(state: &AppState) -> CmdResult<crate::dto::VpnTestResult> {
    let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    check_epoch(state, epoch_before)?;
    let config = state.config_snapshot();
    if !config.campus_vpn.managed {
        validate_campus_ports(state, &config).await?;
        return state
            .vpn
            .test(&config.campus_vpn, &state.secrets, &state.paths)
            .await;
    }
    let live = state
        .vpn
        .live_session(&config.campus_vpn, &state.secrets)
        .await;
    if live == LiveSession::SameSignIn {
        return Ok(crate::dto::VpnTestResult {
            ok: true,
            message:
                "这个账号已经登录，SOCKS5 就绪 / Already signed in with this account and SOCKS5 is ready"
                    .into(),
            log_lines: Vec::new(),
        });
    }
    let was_running = state.engine.is_running().await;
    if was_running {
        state.logs.info(
            "orchestrator",
            "测试校园 VPN 前暂停代理核心并恢复系统代理，防止干扰测试登录",
        );
        let stopped = stop_core(state).await;
        if stopped.state == "error" {
            return Err(CommandError::new(
                "engine",
                stopped
                    .last_error
                    .unwrap_or_else(|| "核心停止未确认 / Core stop was not confirmed".into()),
            ));
        }
    }
    // 同一账号重新登录会把现有会话顶下线，先正常退出，测试后再恢复。
    let replaced = live == LiveSession::SameAccount;
    if replaced {
        state.vpn.stop(&config.campus_vpn).await;
    }
    check_epoch(state, epoch_before)?;
    let result = state
        .vpn
        .test(&config.campus_vpn, &state.secrets, &state.paths)
        .await;
    if state.exiting.load(Ordering::Acquire)
        || state.disconnect_epoch.load(Ordering::Acquire) != epoch_before
    {
        return result;
    }
    let restored = if was_running {
        connect_locked(state, false, epoch_before).await.map(drop)
    } else if replaced && result.as_ref().is_ok_and(|test| test.ok) {
        state
            .vpn
            .start(&config.campus_vpn, &state.secrets, &state.paths, false)
            .await
            .map(drop)
    } else {
        Ok(())
    };
    if let Err(err) = restored {
        state.logs.warn(
            "orchestrator",
            format!("校园 VPN 测试后恢复连接失败，错误类别={}", err.code),
        );
    }
    result
}

/// 保留校内 VPN，用最新的分流规则重建核心。
async fn rebuild_core(state: &AppState, expected_epoch: u64) {
    let stopped = stop_core(state).await;
    let result = if stopped.state == "error" {
        Err(stopped
            .last_error
            .unwrap_or_else(|| "核心停止未确认 / Core stop was not confirmed".into()))
    } else {
        connect_locked(state, false, expected_epoch)
            .await
            .map(drop)
            .map_err(|err| err.to_string())
    };
    if let Err(err) = result {
        state.logs.warn(
            "orchestrator",
            format!("更新校内分流规则失败 / Could not refresh campus routes: {err}"),
        );
    }
}

/// 清除当前配置对应的本地 aTrust 会话并在托管模式下停止当前会话进程。
pub async fn clear_vpn_session(state: &AppState) -> CmdResult<crate::dto::ConfigEnvelope> {
    let _operation = state.connection_operation.lock().await;
    let config = state.config_snapshot();
    let key = super::vpn::session_key(&config.campus_vpn);
    state.secrets.set(&key, "")?;
    state.vpn_credentials_changed.store(true, Ordering::Release);
    if config.campus_vpn.managed
        && config.campus_vpn.protocol == labvpn_core::config::CampusVpnProtocol::ATrust
    {
        let _cancel = state.vpn.cancel_inflight();
        let live = state.vpn.status(&config.campus_vpn).await;
        if matches!(live.state.as_str(), "starting" | "running" | "reusing") {
            let _ = state.vpn.stop(&config.campus_vpn).await;
            if state.engine.is_running().await {
                let _ = dual::unavailable(state, &config).await;
            }
        }
    }
    state.logs.info(
        "vpn",
        "已清除缓存的 aTrust 登录会话 / Cleared cached aTrust session",
    );
    Ok(state.config_envelope())
}

/// 同时检查已保存端口和内核本次会话的实际控制端口。
pub async fn validate_campus_ports(state: &AppState, config: &AppConfig) -> CmdResult<()> {
    let port = config.campus_vpn.socks_port;
    let live = state.engine.status().await;
    if config.dual_campus() {
        let second = config.tongji_vpn.socks_port;
        if let Some(issue) = config
            .errors()
            .into_iter()
            .find(|issue| issue.field.starts_with("tongjiVpn."))
        {
            return Err(CommandError::new("vpn", issue.message));
        }
        if super::ports::campus_conflicts_with_core(second, &config.engine, &live) {
            return Err(super::ports::campus_port_conflict(second));
        }
    }
    if super::ports::campus_conflicts_with_core(port, &config.engine, &live) {
        return Err(super::ports::campus_port_conflict(port));
    }
    if let Some(forward) = &config.campus_vpn.port_forwarding {
        if !config.campus_vpn.managed {
            return Err(CommandError::new(
                "vpnForward",
                "端口转发需要托管 fdu-connect / Forwarding requires managed fdu-connect",
            ));
        }
        if let Some(port) = forward.bind_port() {
            if super::ports::campus_conflicts_with_core(port, &config.engine, &live) {
                return Err(super::ports::forward_port_conflict(port));
            }
        }
    }
    Ok(())
}

/// 独立停止校园 VPN，避免与恢复任务交错。
pub async fn stop_vpn(state: &AppState) -> VpnStatus {
    let cancel = (state.vpn.cancel_inflight(), state.tongji.cancel_inflight());
    let _operation = state.connection_operation.lock().await;
    drop(cancel);
    let config = state.config_snapshot();
    if config.dual_campus() {
        let _ = dual::select_tongji(state, false).await;
        let _ = dual::unavailable(state, &config).await;
    }
    dual::stop_all(state, &config).await
}

/// 校园网状态变化后的联动（由轮询任务调用）。
pub async fn on_campus_changed(app: &AppHandle) {
    let state = app.state::<AppState>();
    let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
    let _operation = state.connection_operation.lock().await;
    let config = state.config_snapshot();
    if !config.campus_vpn.auto_detect_campus {
        return;
    }
    let Some(status) = state.last_campus().await else {
        return;
    };
    if !state.engine.is_running().await {
        return;
    }
    let on_campus = status.on_campus;
    let skip_vpn = config.campus_vpn.skip_when_on_campus && on_campus;
    if skip_vpn || !config.campus_vpn.enabled {
        if let Err(err) = state.engine.apply_campus_target(true).await {
            state.logs.warn(
                "orchestrator",
                format!("校内组切换失败 / Campus route switch failed: {err}"),
            );
            return;
        }
        if skip_vpn
            && config.campus_vpn.enabled
            && (config.campus_vpn.managed || config.dual_campus())
        {
            state
                .logs
                .info("orchestrator", "进入校园网：停止校内 VPN，切为直连");
            let _ = state.vpn.stop(&config.campus_vpn).await;
        }
        return;
    }

    if check_epoch(&state, epoch_before).is_err() {
        return;
    }
    let config = match super::ports::prepare(&state, false).await {
        Ok((config, notices)) if notices.is_empty() => config,
        Ok(_) => {
            // 端口变更后必须同步替换运行中的校内出口。
            rebuild_core(&state, epoch_before).await;
            return;
        }
        Err(_) => {
            state
                .logs
                .warn("vpn", "无法保存新的校内端口 / Cannot save campus port");
            return;
        }
    };
    if let Err(err) = validate_campus_ports(&state, &config).await {
        state.logs.warn("vpn", err.to_string());
        let _ = dual::unavailable(&state, &config).await;
        return;
    }
    let mut current = state.vpn.status(&config.campus_vpn).await;
    if !matches!(current.state.as_str(), "running" | "reusing") {
        prepare_vpn(&state, &config.campus_vpn).await;
        state
            .logs
            .info("orchestrator", "离开校园网：重新连接校内 VPN");
        match state
            .vpn
            .start(&config.campus_vpn, &state.secrets, &state.paths, false)
            .await
        {
            Ok(status) => current = status,
            Err(err) => {
                state
                    .logs
                    .warn("vpn", format!("校内登录未完成，错误类别={}", err.code));
                let _ = dual::unavailable(&state, &config).await;
                return;
            }
        }
        // 网关资源登录后才下发，运行中的核心没有这些规则，需要重建。
        if config.campus_vpn.uses_gateway_routes() {
            rebuild_core(&state, epoch_before).await;
            return;
        }
    }
    let use_direct = !matches!(current.state.as_str(), "running" | "reusing");
    if use_direct {
        state
            .logs
            .warn("orchestrator", "校内 VPN 未就绪 / Campus VPN not ready");
    }
    let applied = if use_direct {
        dual::unavailable(&state, &config).await
    } else {
        state.engine.apply_campus_target(false).await
    };
    if let Err(err) = applied {
        state.logs.warn(
            "orchestrator",
            format!("校内组切换失败 / Campus route switch failed: {err}"),
        );
    }
}

/// 每 15 秒检查核心和 TUN；网络变化或长时间暂停后额外复核 HTTPS 通路。
/// 等待物理地址稳定，避免唤醒期间抢跑；沿用十分钟最多三次的恢复预算。
pub fn spawn_engine_watchdog(app: AppHandle) {
    const WINDOW: Duration = Duration::from_secs(10 * 60);
    tauri::async_runtime::spawn(async move {
        let mut history: Vec<Instant> = Vec::new();
        let mut cap_logged = false;
        let mut resume = super::resume::ResumeRecovery::new(std::time::SystemTime::now());
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let state = app.state::<AppState>();
            let Some(_operation) = state.background_turn().await else {
                continue;
            };
            if !state.connection_requested.load(Ordering::Acquire)
                || state.exiting.load(Ordering::Acquire)
            {
                history.clear();
                cap_logged = false;
                resume.reset(std::time::SystemTime::now());
                continue;
            }
            let path = tokio::task::spawn_blocking(super::resume::physical_path).await;
            let Ok(path) = path else {
                continue;
            };
            if !resume.observe(std::time::SystemTime::now(), path) {
                continue;
            }
            let alive = state.engine.core_alive().await;
            let engine = state.engine.status().await;
            let helper_tun_unhealthy = if alive && engine.tun_enabled {
                if let Ok(token) = super::helper::ensure_token(&state.paths.token_file) {
                    super::helper::request(
                        super::helper::default_port(),
                        &token,
                        labvpn_core::ipc::Command::Status,
                    )
                    .await
                    .ok()
                    .and_then(|resp| resp.status)
                    .and_then(|status| status.tun_healthy)
                        == Some(false)
                } else {
                    false
                }
            } else {
                false
            };
            let tun_inactive = alive
                && engine.tun_enabled
                && (state.engine.tun_active().await == Some(false) || helper_tun_unhealthy);
            let tun_failed = resume.checked_tun(tun_inactive);
            let data_failed = if alive && !tun_inactive && resume.needs_check() {
                resume.checked(super::environment::recovery_data_alive(engine.mixed_port).await)
            } else {
                false
            };
            if alive && !tun_failed && !data_failed {
                history.retain(|when| when.elapsed() < WINDOW);
                continue;
            }
            let now = Instant::now();
            history.retain(|when| now.duration_since(*when) < WINDOW);
            if !should_recover_core(true, false, history.len(), false) {
                if !cap_logged {
                    cap_logged = true;
                    state.logs.error(
                        "engine",
                        "[核心自动恢复] 核心或数据通路异常，10 分钟内已自动恢复 3 次，暂停恢复；请手动检查 / Recovery limit reached; check network",
                    );
                }
                continue;
            }
            history.push(now);
            state.logs.warn(
                "engine",
                if tun_failed {
                    "[网络恢复] 控制 API 在线，但 TUN 连续两轮未生效，重建核心 / TUN inactive on two checks; rebuilding core"
                } else if data_failed {
                    "[网络恢复] 网络变化或长时间暂停后，控制 API 存活但两条 HTTPS 通路连续两轮失败，重建核心 / Data paths failed after network change or pause"
                } else {
                    "[核心自动恢复] 核心无响应，物理网络已稳定，自动恢复连接 / Core unresponsive; physical network is stable"
                },
            );
            if stop_core(&state).await.state == "error" {
                continue;
            }
            resume.reset(std::time::SystemTime::now());
            let epoch_before = state.disconnect_epoch.load(Ordering::Acquire);
            if !state.connection_requested.load(Ordering::Acquire) {
                continue;
            }
            let result = connect_locked(&state, false, epoch_before).await;
            match result {
                Ok(_) => state
                    .logs
                    .info("engine", "[核心自动恢复] 恢复完成，TUN/路由已重建"),
                Err(err) => state.logs.error(
                    "engine",
                    format!("[核心自动恢复] 恢复失败，错误类别={}", err.code),
                ),
            }
        }
    });
}

/// 是否应触发核心自动恢复（纯函数，便于单测）。
fn should_recover_core(running: bool, alive: bool, attempts: usize, in_progress: bool) -> bool {
    const MAX_ATTEMPTS: usize = 3;
    running && !alive && !in_progress && attempts < MAX_ATTEMPTS
}

/// 探测物理出口网卡（跳过 utun/tun/tap 等虚拟网卡）。
pub(super) fn detect_outbound_interface() -> Option<String> {
    use labvpn_core::probe;

    let interfaces = probe::collect_interfaces();
    let candidate = probe::outbound_interface(&interfaces, probe::default_route_ip())
        .map(|iface| iface.name.clone())
        .or_else(platform::default_interface);
    candidate.filter(|name| {
        !name.starts_with("utun")
            && !name.starts_with("tun")
            && !name.starts_with("tap")
            && !name.starts_with("ipsec")
            && !name.starts_with("ppp")
    })
}

/// 只有 TUN 需要 helper；按需启动的平台在用户发起连接时才请求授权。
async fn helper_readiness(
    state: &AppState,
    want_tun: bool,
    interactive: bool,
    warnings: &mut Vec<String>,
) -> (u16, String, bool) {
    let port = helper::default_port();
    if !want_tun {
        return (port, String::new(), false);
    }
    let token = match helper::ensure_token(&state.paths.token_file) {
        Ok(token) => token,
        Err(err) => {
            state
                .logs
                .warn("helper", format!("准备 helper 令牌失败：{err}"));
            return (port, String::new(), false);
        }
    };
    if helper::ON_DEMAND && interactive {
        let started = helper::install(state).await;
        if let Err(err) = &started {
            state.logs.warn("helper", err.to_string());
            warnings.push(err.to_string());
        }
        return (port, token, started.is_ok());
    }
    for _ in 0..3 {
        if let Some(response) = helper::ping(port, &token).await {
            if labvpn_core::ipc::is_compatible(response.protocol_version) {
                return (port, token, true);
            }
            state
                .logs
                .warn("helper", "特权服务协议不兼容，请在设置中更新特权服务");
            warnings.push("特权服务协议不兼容，请在设置中更新 helper 后再使用 TUN；系统代理模式不能接管全部终端流量".to_string());
            return (port, token, false);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    (port, token, false)
}

async fn build_runtime(
    state: &AppState,
    config: &AppConfig,
    on_campus: bool,
    tun_available: bool,
) -> CmdResult<BuiltRuntime> {
    let mut warnings = Vec::new();
    let mut assets: Vec<(String, String)> = Vec::new();

    // 订阅来源
    let profile_source =
        if config.subscription.enabled && !config.subscription.url.trim().is_empty() {
            match subscription::runtime_profile(state, &config.subscription).await {
                Ok((source, yaml)) => {
                    assets.push(("providers/sub.yaml".to_string(), yaml));
                    source
                }
                Err(err) => {
                    warnings.push(format!("订阅内容不可用：{err}"));
                    ProfileSource::None
                }
            }
        } else {
            ProfileSource::None
        };

    // SSH 运行凭据
    let ssh_runtime = if config.ssh_proxy.enabled
        && config
            .ssh_proxy
            .routes
            .iter()
            .any(|route| !route.value.trim().is_empty())
    {
        match config.ssh_proxy.auth {
            SshAuth::Password => {
                let password = config
                    .ssh_proxy
                    .password_ref
                    .as_deref()
                    .and_then(|key| state.secrets.get(key))
                    .or_else(|| state.secrets.get(secret_keys::SSH_PASSWORD));
                match password {
                    Some(password) => Some(SshRuntime {
                        password: Some(password),
                        ..Default::default()
                    }),
                    None => {
                        warnings.push("SSH 密码未配置，SSH 出口已跳过".to_string());
                        None
                    }
                }
            }
            SshAuth::PrivateKey => {
                let path = config
                    .ssh_proxy
                    .private_key_path
                    .as_deref()
                    .unwrap_or_default();
                match crate::util::read_small_file(std::path::Path::new(path), 256 * 1024) {
                    Ok(content) => {
                        assets.push(("keys/ssh_key".to_string(), content));
                        let passphrase = config
                            .ssh_proxy
                            .private_key_passphrase_ref
                            .as_deref()
                            .and_then(|key| state.secrets.get(key));
                        Some(SshRuntime {
                            private_key_path: Some("./keys/ssh_key".to_string()),
                            private_key_passphrase: passphrase,
                            ..Default::default()
                        })
                    }
                    Err(err) => {
                        warnings.push(format!("读取 SSH 私钥失败：{err}"));
                        None
                    }
                }
            }
        }
    } else {
        None
    };

    // 校内 VPN 服务器 IP（用于直连规则 + TUN 路由排除）
    let mut vpn_server_ips = resolve_vpn_server_ips(&config.campus_vpn).await;
    if config.dual_campus() {
        vpn_server_ips.extend(resolve_vpn_server_ips(&config.tongji_vpn.connection()).await);
    }
    let vpn_process_name =
        super::vpn::resolve_effective_binary(&state.app, &config.campus_vpn, &state.paths)
            .await
            .map(|path| labvpn_core::util::process_name(&path.to_string_lossy()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "fdu-connect".to_string());
    let controller_secret = config_service::ensure_controller_secret(&state.secrets, config)?;
    let interfaces = labvpn_core::probe::collect_interfaces();
    let local_subnets = labvpn_core::probe::local_subnets(&interfaces);
    // 显式绑定物理出口网卡：mihomo 的 auto-detect-interface 在 macOS 换网/唤醒后
    // 会出现 `error: interface not found`，所有连接瞬间失败；这里在连接时把当前
    // 物理默认网卡写进配置，避免依赖运行时自动探测。
    let interface_name = detect_outbound_interface();
    if let Some(name) = &interface_name {
        state.logs.info(
            "engine",
            format!("出口网卡：{name}（显式绑定，避免 interface not found）"),
        );
    }

    let context = RuntimeContext {
        on_campus,
        vpn_configured: config.campus_vpn.enabled,
        vpn_running: dual::ready(&state.vpn.status(&config.campus_vpn).await),
        tongji_running: dual::status(state, config)
            .await
            .as_ref()
            .is_some_and(dual::ready),
        vpn_server_ips,
        vpn_process_name,
        core_process_name: "mihomo".to_string(),
        local_subnets,
        tun_available,
        controller_secret,
        profile: profile_source,
        ssh_runtime,
        extra_route_exclude: Vec::new(),
        warnings_in: Vec::new(),
        interface_name,
        campus_routes: if config.dual_campus() {
            state.tongji.campus_routes().await
        } else {
            state.vpn.campus_routes().await
        },
    };
    Ok(BuiltRuntime {
        context,
        assets,
        warnings,
    })
}

async fn resolve_vpn_server_ips(config: &CampusVpnConfig) -> Vec<String> {
    if let Some(override_ip) = config.server_ip_override.as_deref() {
        let trimmed = override_ip.trim();
        if trimmed.parse::<std::net::IpAddr>().is_ok() {
            return vec![trimmed.to_string()];
        }
    }
    let host = config.server.trim();
    if host.is_empty() {
        return Vec::new();
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return vec![host.to_string()];
    }
    match tokio::net::lookup_host((host, config.port)).await {
        Ok(addrs) => {
            let mut ips = Vec::new();
            for addr in addrs {
                let ip = addr.ip();
                let fake = match ip {
                    std::net::IpAddr::V4(v4) => {
                        let octets = v4.octets();
                        octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)
                    }
                    std::net::IpAddr::V6(_) => false,
                };
                if !fake {
                    let s = ip.to_string();
                    if !ips.contains(&s) {
                        ips.push(s);
                    }
                }
            }
            ips
        }
        Err(_) => Vec::new(),
    }
}

/// 解析引擎模式（供 UI 展示 helper 可用性）。
pub async fn helper_available(state: &AppState) -> bool {
    let token = match helper::ensure_token(&state.paths.token_file) {
        Ok(token) => token,
        Err(_) => return false,
    };
    helper::ping(helper::default_port(), &token).await.is_some()
}

/// 生成预览（不启动）。
pub async fn preview(state: &AppState) -> CmdResult<crate::dto::PreviewResult> {
    let config = state.config_snapshot();
    let campus = state
        .last_campus()
        .await
        .map(|status| status.on_campus)
        .unwrap_or(false);
    let helper_ready = helper_available(state).await;
    let built = build_runtime(
        state,
        &config,
        campus,
        config.engine.tun.enabled && helper_ready,
    )
    .await?;
    let generated = generator::generate(&config, &built.context)?;
    // 预览内容脱敏：控制端口 secret / SSH 密码与私钥口令
    let mut yaml = generated.yaml.clone();
    if !built.context.controller_secret.is_empty() {
        yaml = yaml.replace(&built.context.controller_secret, "***REDACTED***");
    }
    if built.context.profile == ProfileSource::Remote {
        let url = config.subscription.url.trim();
        if !url.is_empty() {
            yaml = yaml.replace(url, "***REDACTED***");
        }
    }
    if let Some(ssh) = &built.context.ssh_runtime {
        if let Some(password) = &ssh.password {
            yaml = yaml.replace(password, "***REDACTED***");
        }
        if let Some(passphrase) = &ssh.private_key_passphrase {
            yaml = yaml.replace(passphrase, "***REDACTED***");
        }
    }
    let mut warnings = built.warnings;
    warnings.extend(generated.warnings.clone());
    warnings.sort();
    warnings.dedup();
    Ok(crate::dto::PreviewResult {
        yaml,
        warnings,
        stats: generated.stats,
        rules: generated.plan.rules,
    })
}

/// 构建当前规则计划（用于分流诊断）。
pub async fn rule_plan(state: &AppState) -> CmdResult<labvpn_core::rules::RulePlan> {
    let config = state.config_snapshot();
    let campus = state
        .last_campus()
        .await
        .map(|status| status.on_campus)
        .unwrap_or(false);
    let helper_ready = helper_available(state).await;
    let built = build_runtime(
        state,
        &config,
        campus,
        config.engine.tun.enabled && helper_ready,
    )
    .await?;
    let generated = generator::generate(&config, &built.context)?;
    Ok(generated.plan)
}

#[cfg(test)]
mod recovery_tests {
    use super::should_recover_core;

    #[test]
    fn core_recovery_policy() {
        assert!(!should_recover_core(false, false, 0, false), "未连接不恢复");
        assert!(!should_recover_core(true, true, 0, false), "核心存活不恢复");
        assert!(!should_recover_core(true, false, 0, true), "恢复中不重复");
        assert!(
            !should_recover_core(true, false, 3, false),
            "超过次数不恢复"
        );
        assert!(should_recover_core(true, false, 0, false));
        assert!(should_recover_core(true, false, 2, false));
    }
}
