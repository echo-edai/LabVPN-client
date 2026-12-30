//! 双校连接共用一个核心，校内进程、凭据和出口状态按学校隔离。

use std::sync::atomic::Ordering;

use labvpn_core::config::AppConfig;
use labvpn_core::rules::names;

use crate::dto::VpnStatus;
use crate::error::CmdResult;
use crate::state::AppState;

pub(super) fn ready(status: &VpnStatus) -> bool {
    matches!(status.state.as_str(), "running" | "reusing")
}

/// 单校模式不向前端暴露第二条连接。
pub(crate) async fn status(state: &AppState, config: &AppConfig) -> Option<VpnStatus> {
    if config.dual_campus() {
        Some(state.tongji.status(&config.tongji_vpn.connection()).await)
    } else {
        None
    }
}

/// 切回单校或互换端口时，先释放同济监听，再允许主连接使用。
pub(super) async fn prepare(state: &AppState, config: &AppConfig) {
    if !state.tongji.active().await {
        return;
    }
    let vpn = config.tongji_vpn.connection();
    if !config.dual_campus() || state.tongji.configuration_changed(&vpn).await {
        state.tongji.stop(&vpn).await;
    }
}

/// 保留现有隧道。仅在更改该账号、端口或托管方式后重新登录。
pub(super) async fn start(
    state: &AppState,
    config: &AppConfig,
    interactive: bool,
) -> CmdResult<Option<VpnStatus>> {
    let vpn = config.tongji_vpn.connection();
    if !config.dual_campus() {
        return Ok(None);
    }
    if state
        .tongji_credentials_changed
        .swap(false, Ordering::AcqRel)
        && state.tongji.active().await
    {
        state.tongji.stop(&vpn).await;
    }
    let result = state
        .tongji
        .start(&vpn, &state.secrets, &state.tongji_paths, interactive)
        .await;
    Ok(Some(match result {
        Ok(status) => status,
        Err(err) if err.code == "cleanup" => return Err(err),
        Err(_) => state.tongji.status(&vpn).await,
    }))
}

/// 只测试同济。已连接时检查现有会话，避免重复登录挤掉同一账号。
pub(crate) async fn test(state: &AppState) -> CmdResult<crate::dto::VpnTestResult> {
    use super::vpn::LiveSession;
    use crate::error::CommandError;

    let epoch = state.disconnect_epoch.current();
    let _operation = state.connection_operation.lock().await;
    super::orchestrator::check_epoch(state, epoch)?;
    let config = state.config_snapshot();
    if !config.dual_campus() {
        return Err(CommandError::new(
            "vpn",
            "请先开启双校连接 / Enable dual VPN first",
        ));
    }
    super::orchestrator::validate_campus_ports(state, &config).await?;
    let vpn = config.tongji_vpn.connection();
    if vpn.managed {
        for manager in [&state.tongji, &state.vpn] {
            match state.disconnect_epoch.until(epoch, manager.live_session(&vpn, &state.secrets)).await? {
                LiveSession::SameSignIn => return Ok(crate::dto::VpnTestResult {
                    ok: true,
                    message: "同济会话已就绪 / Tongji session is ready".into(),
                    log_lines: Vec::new(),
                }),
                LiveSession::SameAccount => return Err(CommandError::new("vpn",
                    "正在使用此同济账号，请应用更改后再测试 / Apply changes before testing the active Tongji account")),
                LiveSession::Separate => {}
            }
        }
    }
    state
        .tongji
        .test(&vpn, &state.secrets, &state.tongji_paths)
        .await
}

/// 主开关和失败回滚共用同一条清理路径。复用实例由外部程序拥有。
pub(super) async fn stop_all(state: &AppState, config: &AppConfig) -> VpnStatus {
    let vpn = config.tongji_vpn.connection();
    let (primary, second) =
        tokio::join!(state.vpn.stop(&config.campus_vpn), state.tongji.stop(&vpn));
    match (primary.last_error.as_ref(), second.last_error.as_ref()) {
        (Some(a), Some(b)) => VpnStatus {
            last_error: Some(format!("{a} | {b}")),
            ..primary
        },
        (_, Some(_)) => second,
        _ => primary,
    }
}

/// 在校跳过只切换复旦组。双校模式不能把掉线的内网请求送到其他出口。
pub(super) async fn unavailable(state: &AppState, config: &AppConfig) -> CmdResult<()> {
    if config.dual_campus() && state.engine.is_running().await {
        state
            .engine
            .select_proxy(names::GROUP_CAMPUS, names::REJECT)
            .await
    } else {
        state.engine.apply_campus_target(true).await
    }
}

/// 同济只在自己的端口就绪时放行。
pub(super) async fn select_tongji(state: &AppState, online: bool) -> CmdResult<()> {
    if !state.engine.is_running().await {
        return Ok(());
    }
    let target = if online {
        names::PROXY_TONGJI
    } else {
        names::REJECT
    };
    state.engine.select_proxy(names::GROUP_TONGJI, target).await
}
