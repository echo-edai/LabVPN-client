//! 校园网检测服务：调用核心探测、记录生效状态并在状态变化时联动。

use std::time::Duration;

use labvpn_core::probe::{self, CampusStatus, ProbeInput};
use tauri::{AppHandle, Manager};

use crate::events;
use crate::platform;
use crate::state::AppState;

/// 运行一次系统探测，不修改校园网跟踪器。
async fn detect(state: &AppState) -> CampusStatus {
    let config = state.config_snapshot();
    tokio::task::spawn_blocking(move || {
        let input = ProbeInput::for_campus(
            &config.campus_vpn,
            platform::default_interface(),
            platform::wifi_ssid(),
        );
        probe::detect(&input)
    })
    .await
    .unwrap_or_else(|err| {
        log::warn!("校园网探测任务失败：{err}");
        fallback_status()
    })
    .apply_manual_override(state.campus_override())
}

/// 返回一行不含 SSID、源地址和探测详情的校园网摘要。
fn detection_summary(status: &CampusStatus, pending: bool) -> String {
    let signals = status
        .signals
        .iter()
        .map(|signal| {
            format!(
                "{:?}:ok={}/reliable={}",
                signal.kind, signal.ok, signal.reliable
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "结论={} / result={} reliable={} pending={} interface={} signals=[{}]",
        if status.on_campus { "校内" } else { "校外" },
        if status.on_campus {
            "on-campus"
        } else {
            "off-campus"
        },
        status.reliable,
        pending,
        status.interface.as_deref().unwrap_or("-"),
        signals
    )
}

/// 将一次观测提交给跟踪器并广播生效状态。
async fn observe(state: &AppState, status: CampusStatus, reset: bool) -> (CampusStatus, bool) {
    let (observation, pending, should_log) = {
        let mut tracker = state.campus.lock().await;
        let previous = tracker.last().cloned();
        let previous_pending = tracker.is_pending();
        if reset {
            tracker.reset();
        }
        let observation = tracker.observe(status);
        let pending = tracker.is_pending();
        let should_log = previous
            .as_ref()
            .map(|previous| {
                previous.on_campus != observation.status.on_campus
                    || previous.reliable != observation.status.reliable
            })
            .unwrap_or(true)
            || previous_pending != pending;
        (observation, pending, should_log)
    };

    if should_log {
        state
            .logs
            .info("campus", detection_summary(&observation.status, pending));
    }
    events::emit(
        &state.app,
        events::CAMPUS_STATUS,
        observation.status.clone(),
    );
    (observation.status, observation.changed)
}

/// 观测后在生效状态变化时联动连接流程。
async fn observe_and_link(state: &AppState, status: CampusStatus, reset: bool) -> CampusStatus {
    let (status, changed) = observe(state, status, reset).await;
    if changed {
        crate::services::orchestrator::on_campus_changed(&state.app).await;
    }
    status
}

/// 检测、观测、广播并在生效状态变化时联动。
pub async fn refresh(state: &AppState) -> CampusStatus {
    let status = detect(state).await;
    let auto_detect = state.config_snapshot().campus_vpn.auto_detect_campus;
    observe_and_link(state, status, !auto_detect).await
}

/// 手动覆盖变化后立即清空防抖历史，并按当前覆盖值采用一次观测。
pub async fn refresh_after_override(state: &AppState) -> CampusStatus {
    let status = detect(state).await;
    observe_and_link(state, status, true).await
}

/// 连接流程使用的状态入口。连接流程已经持有连接锁，因此这里只观测和广播，
/// 不再次调用会获取同一把连接锁的联动函数。
pub async fn for_connection(state: &AppState, fresh: bool) -> CampusStatus {
    let auto_detect = state.config_snapshot().campus_vpn.auto_detect_campus;
    if !fresh && auto_detect {
        if let Some(status) = state.last_campus().await {
            return status;
        }
    }
    let status = if auto_detect {
        detect(state).await
    } else {
        fallback_status()
    };
    observe(state, status, true).await.0
}

/// 启动校园网轮询。确认变化期间每 10 秒复核，平时每 60 秒复核。
pub fn spawn_polling(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            if state.config_snapshot().campus_vpn.auto_detect_campus {
                let _ = refresh(&state).await;
                let pending = state.campus.lock().await.is_pending();
                tokio::time::sleep(poll_interval(pending)).await;
            } else {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        }
    });
}

/// 返回最近一次生效状态。尚未检测时通过统一刷新入口检测一次。
pub async fn current(state: &AppState) -> CampusStatus {
    if let Some(status) = state.last_campus().await {
        status
    } else {
        observe(state, detect(state).await, false).await.0
    }
}

/// 校园网探测任务失败时的兜底状态。
pub fn fallback_status() -> CampusStatus {
    CampusStatus {
        on_campus: false,
        confidence: 0.0,
        reliable: false,
        signals: Vec::new(),
        checked_at: chrono::Utc::now(),
        interface: None,
        manual_override: None,
    }
}

fn poll_interval(pending: bool) -> Duration {
    if pending {
        Duration::from_secs(10)
    } else {
        Duration::from_secs(60)
    }
}

#[cfg(test)]
mod tests {
    use super::poll_interval;
    use std::time::Duration;

    #[test]
    fn pending_poll_is_faster_than_steady_poll() {
        assert_eq!(poll_interval(true), Duration::from_secs(10));
        assert_eq!(poll_interval(false), Duration::from_secs(60));
    }
}
