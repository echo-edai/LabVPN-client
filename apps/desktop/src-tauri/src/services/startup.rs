//! 启动不自动连接。恢复失败时保留重试所需的 PID 文件。

use super::{core_bin, engine, helper, vpn};
use crate::error::CmdResult;
use crate::state::AppState;
use std::sync::atomic::Ordering;

/// 调用方持有连接锁，逐个目录检查，单个失败不阻止其他清理。
pub(super) async fn sweep(state: &AppState, core_stopped: bool, errors: &mut Vec<String>) {
    let config = state.config_snapshot();
    let core = core_bin::resolve_core(&state.app, &state.paths).path;
    let tongji = config.tongji_vpn.connection();
    for (paths, profile, manager) in [
        (&state.paths, &config.campus_vpn, &state.vpn),
        (&state.tongji_paths, &tongji, &state.tongji),
    ] {
        if manager.active().await {
            if let Err(err) =
                super::child::recover(&paths.vpn_dir, "login-test.pid", None, true).await
            {
                record(state, errors, err);
            }
            continue;
        }
        let binary = vpn::resolve_binary(&state.app, profile, paths);
        if let Err(err) = vpn::cleanup_stale_vpn(&paths.vpn_dir, binary.as_deref()).await {
            record(state, errors, err);
        }
    }
    if core_stopped {
        if let Err(err) = engine::cleanup_stale_core(&state.paths.core_dir, core.as_deref()).await {
            record(state, errors, err);
        }
    }
    if let Err(err) = super::nodes::recover(&state.paths, core.as_deref()).await {
        record(state, errors, err);
    }
}

fn record(state: &AppState, errors: &mut Vec<String>, err: crate::error::CommandError) {
    if err.code == "cleanup" {
        errors.push(err.to_string());
    } else {
        state.logs.warn("cleanup", err.to_string());
    }
}

/// 已安装的服务保持运行，只停止其核心。
pub(super) async fn stop_previous_helper(state: &AppState) -> CmdResult<()> {
    helper::stop_previous_core(state).await
}

/// 只在连接事务锁内调用。
pub async fn recover(state: &AppState) -> CmdResult<()> {
    state.startup_ready.store(false, Ordering::Release);
    super::orchestrator::cleanup_locked(state, false, true).await?;
    let _profiles = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    if config.engine.connect_on_launch || config.engine.close_other_proxies {
        config.engine.connect_on_launch = false;
        config.engine.close_other_proxies = false;
        state.save_config(config)?;
    }
    state.logs.info("startup", "启动清理完成，等待手动连接");
    Ok(())
}
