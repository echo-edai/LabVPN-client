//! 连接与引擎控制命令。

use tauri::State;

use labvpn_core::probe::CampusStatus;

use crate::dto::{
    ConnectOutcome, EngineStatus, OperationResult, ProxyGroupInfo, SubscriptionNodes,
};
use crate::error::CmdResult;
use crate::services::{campus, nodes, orchestrator};
use crate::state::AppState;

fn outcome(result: orchestrator::ConnectResult, campus: Option<CampusStatus>) -> ConnectOutcome {
    ConnectOutcome {
        engine: result.engine,
        vpn: result.vpn,
        tongji: result.tongji,
        campus,
        mode: result.mode,
        warnings: result.warnings,
    }
}

/// 连接并汇总结果，界面和托盘共用。
pub(crate) async fn connect_outcome(state: &AppState) -> CmdResult<ConnectOutcome> {
    let result = orchestrator::connect(state).await?;
    let campus = campus::current(state).await;
    Ok(outcome(result, Some(campus)))
}

/// 连接（完整编排）。
#[tauri::command]
pub async fn start_engine(state: State<'_, AppState>) -> CmdResult<ConnectOutcome> {
    connect_outcome(state.inner()).await
}

/// 断开连接。
#[tauri::command]
pub async fn stop_engine(state: State<'_, AppState>) -> CmdResult<EngineStatus> {
    orchestrator::disconnect(state.inner()).await
}

/// 重启连接。
#[tauri::command]
pub async fn restart_engine(state: State<'_, AppState>) -> CmdResult<ConnectOutcome> {
    restart_outcome(state.inner()).await
}

pub(crate) async fn restart_outcome(state: &AppState) -> CmdResult<ConnectOutcome> {
    let result = orchestrator::restart(state).await?;
    Ok(outcome(result, Some(campus::current(state).await)))
}

/// 修复端口并保存，不自动连接。
#[tauri::command]
pub async fn repair_ports(state: State<'_, AppState>) -> CmdResult<OperationResult> {
    orchestrator::repair_ports(state.inner()).await
}

/// 应用配置变更（运行中则重启核心）。
#[tauri::command]
pub async fn apply_config(state: State<'_, AppState>) -> CmdResult<Option<ConnectOutcome>> {
    match orchestrator::apply_config(state.inner()).await? {
        Some(result) => {
            let campus = campus::current(state.inner()).await;
            Ok(Some(outcome(result, Some(campus))))
        }
        None => Ok(None),
    }
}

/// 引擎状态。
#[tauri::command]
pub async fn engine_status(state: State<'_, AppState>) -> CmdResult<EngineStatus> {
    Ok(state.engine.status().await)
}

/// 代理组列表。
#[tauri::command]
pub async fn get_proxy_groups(state: State<'_, AppState>) -> CmdResult<Vec<ProxyGroupInfo>> {
    state.engine.proxy_groups().await
}

/// 切换代理组。
#[tauri::command]
pub async fn select_proxy(
    state: State<'_, AppState>,
    group: String,
    name: String,
) -> CmdResult<OperationResult> {
    nodes::select_group(&state, &group, name).await
}

/// 延迟测试。
#[tauri::command]
pub async fn test_proxy_delay(state: State<'_, AppState>, name: String) -> CmdResult<u32> {
    state.engine.delay_test(&name).await
}

/// 校园网状态（refresh=true 强制重新检测）。
#[tauri::command]
pub async fn get_campus_status(
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> CmdResult<CampusStatus> {
    if refresh.unwrap_or(false) {
        let status = campus::detect(state.inner()).await;
        let _ = campus::update(state.inner(), status.clone()).await;
        Ok(status)
    } else {
        Ok(campus::current(state.inner()).await)
    }
}

/// 设置校园网手动覆盖（None=自动）。
#[tauri::command]
pub async fn set_campus_override(
    state: State<'_, AppState>,
    value: Option<bool>,
) -> CmdResult<CampusStatus> {
    state.set_campus_override(value);
    let status = campus::detect(state.inner()).await;
    let _ = campus::update(state.inner(), status.clone()).await;
    if state.engine.is_running().await {
        orchestrator::on_campus_changed(&state.app).await;
    }
    Ok(status)
}

/// 校园网探测所需信息（用于设置页展示）。
#[tauri::command]
pub fn campus_override(state: State<'_, AppState>) -> Option<bool> {
    state.campus_override()
}

/// 手动触发一次完整校园网检测并联动。
#[tauri::command]
pub async fn refresh_campus(state: State<'_, AppState>) -> CmdResult<CampusStatus> {
    let status = campus::detect(state.inner()).await;
    let changed = campus::update(state.inner(), status.clone()).await;
    if changed {
        orchestrator::on_campus_changed(&state.app).await;
    }
    Ok(status)
}

/// 订阅节点候选列表（读取本地缓存解析，用于手动固定节点）。
#[tauri::command]
pub fn get_node_candidates(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    crate::services::subscription::node_candidates(&state.paths)
}

/// 手动固定节点：持久化到配置并立即热切换（无需重启核心）。
#[tauri::command]
pub async fn select_node(state: State<'_, AppState>, name: String) -> CmdResult<OperationResult> {
    nodes::select(state.inner(), Some(name)).await
}

/// 切换为自动选择最快的节点。
#[tauri::command]
pub async fn select_node_auto(state: State<'_, AppState>) -> CmdResult<OperationResult> {
    nodes::select(state.inner(), None).await
}

/// 当前订阅的完整节点列表。
#[tauri::command]
pub async fn get_subscription_nodes(state: State<'_, AppState>) -> CmdResult<SubscriptionNodes> {
    nodes::get(state.inner()).await
}

/// 省略名称时测试全部节点。
#[tauri::command]
pub async fn test_subscription_nodes(
    state: State<'_, AppState>,
    names: Option<Vec<String>>,
) -> CmdResult<SubscriptionNodes> {
    nodes::test(state.inner(), names).await
}

/// 停止测速并等待临时核心退出。
#[tauri::command]
pub async fn cancel_node_test(state: State<'_, AppState>) -> CmdResult<()> {
    state.nodes.cancel_test().await
}
