//! 订阅拉取、解析、缓存与配置写回。

use crate::dto::{ConfigEnvelope, SubscriptionInfo};
use crate::error::{CmdResult, CommandError};
use crate::paths::AppPaths;
use crate::state::AppState;
use crate::util::redact_url;
use chrono::Utc;
use labvpn_core::config::{
    subscription_profile_id, AppConfig, NodeSelectionMode, SavedSubscription, SubscriptionConfig,
    TrafficInfo,
};
use labvpn_core::generator::ProfileSource;
use labvpn_core::subscription::{self as core_sub, PreparedSubscription, SubscriptionFormat};

/// 拉取结果。
pub struct FetchResult {
    /// 原始内容
    pub content: String,
    /// 流量信息（响应头）
    pub traffic: Option<TrafficInfo>,
    /// 是否通过代理拉取（IP 鉴权机场需要保持本地缓存，避免 mihomo 直连拉取再次 403）
    pub via_proxy: bool,
}

/// 解析 file:// URL 为本地路径。
///
/// 兼容：
/// - `file:///C:/Users/x/sub.yaml`（RFC 8089 三斜杠，Windows）
/// - `file://C:/Users/x/sub.yaml`（非标准两斜杠）
/// - `file:///home/user/sub.yaml`（Unix）
/// - `file://localhost/...`
/// - 百分号编码（空格/中文）
fn file_url_to_path(url: &str) -> Result<std::path::PathBuf, String> {
    let rest = url
        .strip_prefix("file://")
        .ok_or_else(|| "不是 file:// 地址".to_string())?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    // Windows 三斜杠：/C:/... -> C:/...
    let rest = if rest.len() >= 3
        && rest.as_bytes()[0] == b'/'
        && rest.as_bytes()[1].is_ascii_alphabetic()
        && rest.as_bytes()[2] == b':'
    {
        &rest[1..]
    } else {
        rest
    };
    if rest.trim().is_empty() {
        return Err("file:// 地址缺少文件路径".to_string());
    }
    let decoded = percent_decode(rest)?;
    Ok(std::path::PathBuf::from(decoded))
}

/// 解码 URL 中的百分号编码（UTF-8）。
fn percent_decode(input: &str) -> Result<String, String> {
    core_sub::percent_decode(input).ok_or_else(|| "file:// 地址包含无效编码".to_string())
}

/// 规范化自定义代理地址（支持纯端口）。
fn normalize_proxy(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(port) = value.parse::<u16>() {
        return Some(format!("http://127.0.0.1:{port}"));
    }
    if value.starts_with("http://") || value.starts_with("https://") {
        Some(value.to_string())
    } else {
        None
    }
}

/// 候选拉取通道（标签, 代理地址）。
async fn candidate_proxies(
    state: &AppState,
    config: &SubscriptionConfig,
) -> Vec<(String, Option<String>)> {
    use labvpn_core::config::SubscriptionFetchMode;
    let engine_proxy = {
        let status = state.engine.status().await;
        if status.running {
            Some(format!("http://127.0.0.1:{}", status.mixed_port))
        } else {
            None
        }
    };
    let system_proxy = tokio::task::spawn_blocking(crate::platform::system_proxy_port)
        .await
        .ok()
        .flatten()
        .map(|port| format!("http://127.0.0.1:{port}"));
    let custom_proxy = config.fetch_proxy.as_deref().and_then(normalize_proxy);
    let env_proxy = [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "ALL_PROXY",
        "https_proxy",
        "http_proxy",
        "all_proxy",
    ]
    .iter()
    .find_map(|key| std::env::var(key).ok())
    .and_then(|value| normalize_proxy(&value));

    let mut candidates: Vec<(String, Option<String>)> = Vec::new();
    let mut push = |label: &str, proxy: Option<String>| {
        if candidates
            .iter()
            .all(|(existing, existing_proxy)| existing != label && *existing_proxy != proxy)
        {
            candidates.push((label.to_string(), proxy));
        }
    };

    match config.fetch_mode {
        SubscriptionFetchMode::Direct => push("直连", None),
        SubscriptionFetchMode::SystemProxy => push("系统代理", system_proxy),
        SubscriptionFetchMode::Custom => push("自定义代理", custom_proxy),
        SubscriptionFetchMode::Auto => {
            push("直连", None);
            if let Some(proxy) = engine_proxy.clone() {
                push("本机 mihomo", Some(proxy));
            }
            if let Some(proxy) = system_proxy.clone() {
                push("系统代理", Some(proxy));
            }
            if let Some(proxy) = custom_proxy.clone() {
                push("自定义代理", Some(proxy));
            }
            if let Some(proxy) = env_proxy {
                push("环境变量代理", Some(proxy));
            }
        }
    }
    candidates
}

fn client_for(proxy: Option<&str>) -> CmdResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(25));
    builder = match proxy {
        Some(proxy) => builder
            .proxy(reqwest::Proxy::all(proxy).map_err(|err| {
                CommandError::new("subscription", format!("代理地址无效: {err}"))
            })?),
        None => builder.no_proxy(),
    };
    builder
        .build()
        .map_err(|err| CommandError::new("subscription", format!("初始化 HTTP 客户端失败: {err}")))
}

/// 单次 HTTP 拉取；非 2xx 时仅保留状态和 IP 鉴权标志。
async fn fetch_once(
    config: &SubscriptionConfig,
    url: &str,
    proxy: Option<&str>,
) -> Result<FetchResult, String> {
    let client = client_for(proxy).map_err(|err| err.to_string())?;
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, &config.user_agent)
        .header(reqwest::header::ACCEPT, "*/*")
        .send()
        .await
        .map_err(|err| format!("请求失败: {}", err.without_url()))?;
    let status = response.status();
    if !status.is_success() {
        // 错误页可能回显订阅地址或整条节点链接。
        let body = response.text().await.unwrap_or_default();
        let reason = if body.contains("AUTH_FAIL") || body.contains("IP鉴权") {
            " (AUTH_FAIL)"
        } else {
            ""
        };
        return Err(format!("HTTP {status}{reason}"));
    }
    let traffic = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .and_then(core_sub::parse_userinfo);
    let content = response
        .text()
        .await
        .map_err(|err| format!("读取内容失败: {}", err.without_url()))?;
    Ok(FetchResult {
        content,
        traffic,
        via_proxy: proxy.is_some(),
    })
}

/// 拉取订阅内容（支持 http(s) 与 file://）。
///
/// `fetch_mode` 控制 HTTP 拉取通道；自动模式下依次尝试直连 / 本机 mihomo / 系统代理 / 自定义代理，
/// 以解决「机场启用 IP 鉴权，直连返回 403」的问题。
pub async fn fetch(state: &AppState, config: &SubscriptionConfig) -> CmdResult<FetchResult> {
    let url = config.url.trim();
    if url.is_empty() {
        return Err(CommandError::new("subscription", "订阅地址为空"));
    }
    if url.starts_with("file://") {
        let path = file_url_to_path(url).map_err(|err| {
            CommandError::new("subscription", format!("file:// 地址格式不合法：{err}"))
        })?;
        let content = std::fs::read_to_string(&path).map_err(|err| {
            CommandError::new(
                "subscription",
                format!("读取本地订阅失败（{}）：{err}", path.display()),
            )
        })?;
        return Ok(FetchResult {
            content,
            traffic: None,
            via_proxy: false,
        });
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(CommandError::new(
            "subscription",
            "订阅地址必须以 http(s):// 或 file:// 开头",
        ));
    }

    let candidates = candidate_proxies(state, config).await;
    let mut failures: Vec<String> = Vec::new();
    for (label, proxy) in &candidates {
        match fetch_once(config, url, proxy.as_deref()).await {
            Ok(result) => {
                if result.via_proxy {
                    state
                        .logs
                        .info("subscription", format!("订阅已通过代理拉取（{label}）"));
                }
                return Ok(result);
            }
            Err(err) => failures.push(format!("{label}：{err}")),
        }
    }

    let mut detail = failures.join("；");
    if !detail.is_empty() {
        detail.push('。');
    }
    detail.push_str(
        "如果响应包含「IP鉴权 / AUTH_FAIL」，说明该机场对订阅来源 IP 做了白名单：\
         请把「订阅拉取方式」改为自定义代理，并填写你本机代理的端口（如 Clash Verge 的 7897）。",
    );
    Err(CommandError::new("subscription", "订阅拉取失败").with_detail(detail))
}

/// 保存订阅内容到缓存文件（0600，原子写入并拒绝跟随符号链接）。
fn save_profile(path: &std::path::Path, content: &str) -> CmdResult<()> {
    let tmp = path.with_extension("yaml.tmp");
    crate::services::engine::write_private_file(&tmp, content.as_bytes(), true)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub(super) fn profile_cache_path(paths: &AppPaths, id: &str) -> CmdResult<std::path::PathBuf> {
    let safe = id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !id.is_empty();
    if !safe {
        return Err(CommandError::new("subscription", "订阅档案标识不合法"));
    }
    Ok(paths.profiles_dir.join(format!("{id}.yaml")))
}

/// 分享链接只能由应用转换，核心直接读取转换后的本地节点。
fn local_only(url: &str, format: SubscriptionFormat) -> bool {
    format != SubscriptionFormat::ClashYaml
        || !(url.starts_with("http://") || url.starts_with("https://"))
}

fn read_cache(path: &std::path::Path) -> CmdResult<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// 当前档案、活动缓存和配置一起更新。保存失败时恢复旧缓存。
async fn save_active(
    state: &AppState,
    mut config: AppConfig,
    profile: Option<&PreparedSubscription<'_>>,
    write_named: bool,
) -> CmdResult<bool> {
    state.nodes.wait_cancelled().await;
    let paths = &state.paths;
    std::fs::create_dir_all(&paths.profiles_dir)?;
    let active = &paths.profile_file;
    let old = read_cache(active)?;
    let sub = &mut config.subscription;
    let mut updated = Vec::new();
    let catalog = profile.map(core_sub::Catalog::from_profile).transpose()?;
    // 切换、删除或刷新后，失效的手动选择回到自动组。
    let node = &mut config.node_selection;
    if node.mode == NodeSelectionMode::Manual
        && !catalog.as_ref().is_some_and(|c| {
            c.nodes
                .iter()
                .any(|(name, _)| Some(name) == node.selected.as_ref())
        })
    {
        node.mode = NodeSelectionMode::Auto;
        node.selected = None;
    }
    if let (Some(profile), Some(catalog)) = (profile, catalog.as_ref()) {
        sub.use_remote_provider &= !local_only(&sub.url, profile.format);
        sub.proxy_count = Some(catalog.nodes.len());
        if write_named {
            let named = profile_cache_path(paths, sub.active_id.as_deref().unwrap_or_default())?;
            let previous = read_cache(&named)?;
            if previous.as_deref() != Some(profile.yaml.as_ref()) {
                save_profile(&named, &profile.yaml)?;
                updated.push((named, previous));
            }
        }
    }
    let prior = state.config_snapshot();
    let previous = prior.subscription;
    let next = profile.map(|p| p.yaml.as_ref());
    let reload = previous.url != sub.url
        || prior.node_selection != config.node_selection
        || previous.use_remote_provider != sub.use_remote_provider
        || previous.enabled != sub.enabled
        || old.as_deref() != next;
    let save = || -> CmdResult<()> {
        if old.as_deref() != next {
            if let Some(yaml) = next {
                save_profile(active, yaml)?;
            } else {
                std::fs::remove_file(active)?;
            }
            updated.push((active.clone(), old));
        }
        state.save_config(config)
    };
    if let Err(error) = save() {
        for (path, content) in updated {
            if let Some(content) = content {
                save_profile(&path, &content)?;
            } else {
                crate::services::engine::secure_remove(&path);
            }
        }
        return Err(error);
    }
    if let Some(catalog) = catalog {
        if super::nodes::prune(paths, &state.config_snapshot().subscription, &catalog).is_err() {
            // 活动订阅已提交，缓存写入异常不能阻断核心重载。读取时仍按现存节点过滤。
            state
                .logs
                .warn("nodes", "无法更新测速缓存 / Could not update delay cache");
        }
    }
    Ok(reload)
}

fn fallback_name_for_url(url: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(url.trim()) {
        if let Some(host) = parsed.host_str() {
            return host.to_string();
        }
    }
    "我的订阅".to_string()
}

fn upsert_saved_profile(
    sub: &mut SubscriptionConfig,
    url: &str,
    name: Option<&str>,
    proxy_count: Option<usize>,
    last_updated: Option<chrono::DateTime<Utc>>,
    traffic: Option<TrafficInfo>,
    activate: bool,
) -> String {
    let trimmed_url = url.trim();
    let existing_id = sub
        .profiles
        .iter()
        .find(|item| item.url.trim() == trimmed_url)
        .map(|item| item.id.clone());
    let id = existing_id.unwrap_or_else(|| subscription_profile_id(trimmed_url));
    let resolved_name = name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    if let Some(entry) = sub.profiles.iter_mut().find(|item| item.id == id) {
        if let Some(next_name) = resolved_name {
            entry.name = next_name;
        }
        entry.url = trimmed_url.to_string();
        if proxy_count.is_some() {
            entry.proxy_count = proxy_count;
        }
        if last_updated.is_some() {
            entry.last_updated = last_updated;
        }
        if traffic.is_some() {
            entry.traffic = traffic;
        }
    } else {
        sub.profiles.push(SavedSubscription {
            id: id.clone(),
            name: resolved_name.unwrap_or_else(|| fallback_name_for_url(trimmed_url)),
            url: trimmed_url.to_string(),
            proxy_count,
            last_updated,
            traffic,
        });
    }
    if activate {
        sub.active_id = Some(id.clone());
    }
    id
}

/// 从配置生成展示信息。
pub fn info_from_config(paths: &AppPaths, config: &SubscriptionConfig) -> SubscriptionInfo {
    // 切换订阅后以活动缓存为准，配置中可能仍保留旧的节点数。
    let summary = std::fs::read_to_string(&paths.profile_file)
        .ok()
        .and_then(|text| core_sub::summarize(&text).ok());
    info_with_summary(config, summary)
}

fn info_with_summary(
    config: &SubscriptionConfig,
    summary: Option<core_sub::SubscriptionSummary>,
) -> SubscriptionInfo {
    let mut info = SubscriptionInfo {
        enabled: config.enabled,
        name: config.name.clone(),
        url_masked: redact_url(&config.url),
        proxy_count: config.proxy_count.unwrap_or(0),
        group_count: 0,
        last_updated: config
            .last_updated
            .map(|time| time.format("%Y-%m-%d %H:%M").to_string()),
        traffic: config.traffic.clone(),
        warnings: Vec::new(),
        format: None,
        local_only: config.url.starts_with("file://"),
        proxy_names: Vec::new(),
    };
    if let Some(summary) = summary {
        info.proxy_count = summary.proxy_count;
        info.group_count = summary.group_count;
        info.proxy_names = summary.proxy_names;
        info.format = Some(summary.format.label_zh().to_string());
        info.local_only = local_only(&config.url, summary.format);
        info.warnings = summary.warnings;
    } else {
        info.warnings
            .push("尚无可用的订阅缓存 / No usable subscription cache".into());
    }
    info
}

/// 导入订阅：拉取 → 校验格式 → 缓存 → 写回配置。
pub async fn import(
    state: &AppState,
    url: &str,
    name: Option<&str>,
    persist: bool,
) -> CmdResult<SubscriptionInfo> {
    let (info, reload) = download(state, url, name, persist).await?;
    if reload {
        reload_if_running(state).await;
    }
    Ok(info)
}

/// 启动时补缓存也走这条路径，避免持有连接锁时再次触发重载。
async fn download(
    state: &AppState,
    url: &str,
    name: Option<&str>,
    persist: bool,
) -> CmdResult<(SubscriptionInfo, bool)> {
    let previous = state.config_snapshot().subscription;
    let mut request = previous.clone();
    request.url = url.trim().to_string();
    let result = fetch(state, &request).await?;
    let prepared = core_sub::prepare(&result.content)?;
    let summary = prepared.summary();
    let _guard = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    if persist && config.subscription != previous {
        return Err(CommandError::new(
            "subscription",
            "订阅已变更，请重试 / Subscription changed, please retry",
        ));
    }
    config.subscription.url = request.url;
    config.subscription.enabled = true;
    let saved_name = name
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .or_else(|| {
            config
                .subscription
                .profiles
                .iter()
                .find(|p| p.url.trim() == url.trim())
                .map(|p| p.name.clone())
        })
        .unwrap_or_else(|| fallback_name_for_url(url));
    let updated_at = Utc::now();
    let traffic_info = result.traffic;
    let count = Some(summary.proxy_count);
    config.subscription.name = saved_name.clone();
    config.subscription.last_updated = Some(updated_at);
    config.subscription.traffic = traffic_info.clone();
    config.subscription.proxy_count = count;
    upsert_saved_profile(
        &mut config.subscription,
        url,
        Some(&saved_name),
        count,
        Some(updated_at),
        traffic_info,
        true,
    );
    if result.via_proxy {
        config.subscription.use_remote_provider = false;
    }
    config.ui.setup_completed = true;
    let info = info_with_summary(&config.subscription, Some(summary));
    let reload = persist && save_active(state, config, Some(&prepared), true).await?;
    state.logs.info(
        "subscription",
        format!(
            "订阅已导入：{} 个节点，{} 个代理组",
            info.proxy_count, info.group_count
        ),
    );
    Ok((info, reload))
}

async fn reload_if_running(state: &AppState) {
    if state.engine.is_running().await {
        if let Err(err) = crate::services::orchestrator::apply_config(state).await {
            state.logs.warn(
                "subscription",
                format!(
                    "订阅已更新，但重载核心失败：{}",
                    super::vpn::safe_error(&err)
                ),
            );
        }
    }
}

/// 核心和手动选择列表共用解析结果，兼容尚未转换的缓存。
pub fn node_candidates(paths: &AppPaths) -> CmdResult<Vec<String>> {
    let Some(content) = read_cache(&paths.profile_file)? else {
        return Ok(Vec::new());
    };
    Ok(
        core_sub::Catalog::from_profile(&core_sub::prepare(&content)?)?
            .nodes
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    )
}

/// 远程 provider 也需要同步最新导入的节点，避免切换订阅后使用上次的缓存。
pub async fn runtime_profile(
    state: &AppState,
    config: &SubscriptionConfig,
) -> CmdResult<(ProfileSource, String)> {
    if !state.paths.profile_file.exists() {
        download(state, &config.url, Some(&config.name), true).await?;
    }
    let _guard = state.subscription_operation.lock().await;
    let current = state.config_snapshot().subscription;
    if current.url != config.url {
        return Err(CommandError::new(
            "subscription",
            "订阅已切换 / Subscription changed",
        ));
    }
    let content = std::fs::read_to_string(&state.paths.profile_file)?;
    provider_content(&current, &content)
}

fn provider_content(
    current: &SubscriptionConfig,
    content: &str,
) -> CmdResult<(ProfileSource, String)> {
    let profile = core_sub::prepare(content)?;
    let catalog = core_sub::Catalog::from_profile(&profile)?;
    if catalog.normalized
        || !current.use_remote_provider
        || local_only(&current.url, profile.format)
    {
        return Ok((ProfileSource::Local, catalog.provider()?));
    }
    let source = if catalog.notices.is_empty() {
        ProfileSource::Remote
    } else {
        ProfileSource::RemoteFiltered
    };
    Ok((source, profile.yaml.into_owned()))
}

/// 刷新当前订阅（应用启动/定时任务调用）。
pub async fn refresh(state: &AppState) -> CmdResult<SubscriptionInfo> {
    let config = state.config_snapshot();
    if !config.subscription.enabled || config.subscription.url.trim().is_empty() {
        return Ok(info_from_config(&state.paths, &config.subscription));
    }
    import(
        state,
        &config.subscription.url.clone(),
        Some(&config.subscription.name.clone()),
        true,
    )
    .await
}

/// 仅添加或更新已保存订阅条目（不立即拉取网络）。
pub async fn add_saved(
    state: &AppState,
    url: &str,
    name: Option<&str>,
) -> CmdResult<ConfigEnvelope> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://"))
    {
        return Err(CommandError::new(
            "subscription",
            "订阅地址必须以 http(s):// 或 file:// 开头",
        ));
    }
    let _guard = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    let had_active = !config.subscription.url.trim().is_empty();
    let id = upsert_saved_profile(
        &mut config.subscription,
        trimmed,
        name,
        None,
        None,
        None,
        !had_active,
    );
    if !had_active {
        if let Some(profile) = config
            .subscription
            .profiles
            .iter()
            .find(|item| item.id == id)
            .cloned()
        {
            config.subscription.enabled = true;
            config.subscription.url = profile.url;
            config.subscription.name = profile.name;
        }
    }
    config.ui.setup_completed = true;
    state.save_config(config)?;
    Ok(state.config_envelope())
}

/// 切换至已保存的订阅档案（优先使用本地已缓存 YAML，必要时在线拉取；运行中热重载核心）。
pub async fn select_saved(state: &AppState, id: &str) -> CmdResult<SubscriptionInfo> {
    let guard = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    let profile = config
        .subscription
        .profiles
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| CommandError::new("subscription", "未找到对应的已保存订阅"))?;
    let Some(content) = read_cache(&profile_cache_path(&state.paths, id)?)? else {
        drop(guard);
        return import(state, &profile.url, Some(&profile.name), true).await;
    };
    let prepared = core_sub::prepare(&content)?;
    activate(&mut config.subscription, profile);
    config.ui.setup_completed = true;
    let info = info_with_summary(&config.subscription, Some(prepared.summary()));
    let reload = save_active(state, config, Some(&prepared), false).await?;
    drop(guard);
    if reload {
        reload_if_running(state).await;
    }
    Ok(info)
}

fn activate(sub: &mut SubscriptionConfig, profile: SavedSubscription) {
    sub.enabled = true;
    sub.active_id = Some(profile.id);
    sub.url = profile.url;
    sub.name = profile.name;
    sub.proxy_count = profile.proxy_count;
    sub.last_updated = profile.last_updated;
    sub.traffic = profile.traffic;
}

/// 删除已保存订阅档案；若删除的是当前激活项则回退下一条或清空激活订阅。
pub async fn delete_saved(state: &AppState, id: &str) -> CmdResult<ConfigEnvelope> {
    let guard = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    let sub = &mut config.subscription;
    let before = sub.profiles.len();
    sub.profiles.retain(|item| item.id != id);
    if sub.profiles.len() == before {
        return Err(CommandError::new("subscription", "未找到要删除的订阅档案"));
    }
    let path = profile_cache_path(&state.paths, id)?;
    let active = sub.active_id.as_deref() == Some(id);
    if active {
        let content = if let Some(next) = sub.profiles.first().cloned() {
            let cache = read_cache(&profile_cache_path(&state.paths, &next.id)?)?;
            activate(sub, next);
            cache
        } else {
            sub.active_id = None;
            sub.enabled = false;
            sub.url.clear();
            sub.name = "我的订阅".to_string();
            sub.proxy_count = None;
            sub.last_updated = None;
            sub.traffic = None;
            None
        };
        let prepared = content.as_deref().map(core_sub::prepare).transpose()?;
        save_active(state, config, prepared.as_ref(), false).await?;
    } else {
        state.save_config(config)?;
    }
    crate::services::engine::secure_remove(&path);
    crate::services::engine::secure_remove(&path.with_extension("delays.json"));
    drop(guard);
    if active {
        reload_if_running(state).await;
    }
    Ok(state.config_envelope())
}

/// 仅探测订阅可用性（不写配置）。
pub async fn test_url(state: &AppState, url: &str) -> CmdResult<SubscriptionInfo> {
    let mut config = state.config_snapshot();
    config.subscription.url = url.trim().to_string();
    config.subscription.enabled = true;
    let result = fetch(state, &config.subscription).await?;
    let summary = core_sub::summarize(&result.content)?;
    config.subscription.last_updated = None;
    config.subscription.traffic = result.traffic;
    Ok(info_with_summary(&config.subscription, Some(summary)))
}

#[cfg(test)]
mod tests {
    use super::{file_url_to_path, normalize_proxy, percent_decode};

    #[tokio::test]
    async fn cancel_stalled_subscription_then_reconnect() {
        use std::sync::Arc;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            sync::Mutex,
            time::{timeout, Duration},
        };

        let server = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}/profile", server.local_addr().unwrap());
        let epoch = Arc::new(crate::state::ConnectionEpoch::default());
        let operation = Arc::new(Mutex::new(()));
        let connect = || {
            let (epoch, operation, url) = (epoch.clone(), operation.clone(), url.clone());
            let expected = epoch.current();
            tokio::spawn(async move {
                let _lock = operation.lock().await;
                epoch
                    .until(expected, super::fetch_once(&Default::default(), &url, None))
                    .await
            })
        };
        let first = connect();
        let (mut silent, _) = server.accept().await.unwrap();
        assert!(silent.read(&mut [0; 1024]).await.unwrap() > 0);
        timeout(Duration::from_secs(2), async {
            epoch.advance();
            let _disconnect = operation.lock().await;
            assert!(matches!(first.await.unwrap(), Err(err) if err.code == "lifecycle"));
        })
        .await
        .expect("取消必须立即释放连接事务锁");
        let next = connect();
        let (mut socket, _) = server.accept().await.unwrap();
        assert!(socket.read(&mut [0; 1024]).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nproxies: []")
            .await
            .unwrap();
        assert_eq!(next.await.unwrap().unwrap().unwrap().content, "proxies: []");
    }

    #[test]
    fn notices_preserve_remote_updates_and_local_filtering() {
        use labvpn_core::generator::{generate, ProfileSource, RuntimeContext};
        let mut config = labvpn_core::AppConfig::default();
        config.subscription.enabled = true;
        config.subscription.use_remote_provider = true;
        config.subscription.url = "https://example.invalid/sub".into();
        config.subscription.update_interval_hours = 7;
        let notice =
            "proxies:\n - {name: '剩余流量 1G', type: http, server: 127.0.0.1, port: 80}\n";
        let node = " - {name: A, type: http, server: 127.0.0.1, port: 80}\n";
        let yaml = format!("{notice}{node}");
        for (text, filtered) in [(&yaml[..], true), (notice, false)] {
            let (profile, _) = super::provider_content(&config.subscription, text).unwrap();
            let ctx = RuntimeContext {
                profile,
                ..Default::default()
            };
            let generated = generate(&config, &ctx).unwrap();
            let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated.yaml).unwrap();
            let provider = &value["proxy-providers"]["sub"];
            assert_eq!(provider["type"], "http");
            assert_eq!(provider["interval"], 7 * 3600);
            assert_eq!(provider.get("exclude-filter").is_some(), filtered);
        }
        assert_eq!(
            super::provider_content(&config.subscription, &format!("{yaml}{node}"))
                .unwrap()
                .0,
            ProfileSource::Local
        );
        config.subscription.use_remote_provider = false;
        let (profile, content) = super::provider_content(&config.subscription, &yaml).unwrap();
        assert_eq!(profile, ProfileSource::Local);
        assert!(!content.contains("剩余流量"));
    }

    #[test]
    fn parses_file_urls() {
        // Windows 标准三斜杠
        assert_eq!(
            file_url_to_path("file:///C:/Users/me/sub.yaml")
                .expect("triple slash")
                .to_string_lossy(),
            "C:/Users/me/sub.yaml"
        );
        // Windows 非标准两斜杠
        assert_eq!(
            file_url_to_path("file://C:/Users/me/sub.yaml")
                .expect("double slash")
                .to_string_lossy(),
            "C:/Users/me/sub.yaml"
        );
        // Unix 绝对路径
        assert_eq!(
            file_url_to_path("file:///tmp/sub.yaml")
                .expect("unix")
                .to_string_lossy(),
            "/tmp/sub.yaml"
        );
        // localhost + 百分号编码
        assert_eq!(
            file_url_to_path("file://localhost/tmp/ci%20la%20sub.yaml")
                .expect("localhost")
                .to_string_lossy(),
            "/tmp/ci la sub.yaml"
        );
        assert!(file_url_to_path("file://").is_err());
    }

    #[test]
    fn decodes_percent_and_rejects_bad_encoding() {
        assert_eq!(percent_decode("a%20b%E4%B8%AD").expect("decode"), "a b中");
        assert!(percent_decode("bad%2").is_err());
        assert!(percent_decode("bad%ZZ").is_err());
    }

    #[test]
    fn normalizes_proxy_addresses() {
        assert_eq!(
            normalize_proxy("7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy("http://127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert!(normalize_proxy("socks5://127.0.0.1:1080").is_none());
        assert!(normalize_proxy("").is_none());
    }
}
