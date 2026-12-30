//! LabVPN 桌面应用入口。
//!
//! 组装 Tauri 插件、全局状态、系统托盘、后台任务与全部命令。

mod commands;
mod dto;
mod error;
mod events;
mod paths;
mod platform;
mod services;
mod state;
mod tray;
mod util;

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Manager, PhysicalPosition, PhysicalSize, RunEvent, WindowEvent};

/// 退出清理只执行一次。
static EXIT_CLEANED: AtomicBool = AtomicBool::new(false);

use crate::state::AppState;

/// 启动 LabVPN。
pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let app = match tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle)?;
            app.manage(state);
            tray::setup(app.handle())?;
            if let Some(window) = app.get_webview_window("main") {
                if let Err(err) = fit_to_screen(&window) {
                    log::warn!("按屏幕调整窗口失败: {err}");
                }
            }
            services::campus::spawn_polling(handle.clone());
            services::stats::spawn(handle.clone());
            spawn_startup_tasks(handle.clone());
            services::vpn::spawn_health_monitor(handle.clone());
            services::orchestrator::spawn_engine_watchdog(handle.clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.config_snapshot().ui.tray && tray::exists(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::config::get_config,
            commands::config::save_config,
            commands::config::reset_config,
            commands::config::export_config,
            commands::config::import_config,
            commands::config::validate_config,
            commands::config::preview_config,
            commands::config::get_presets,
            commands::config::preview_rule_import,
            commands::config::imported_rules_status,
            commands::config::validate_rules,
            commands::config::diagnose_target,
            commands::config::live_hits,
            commands::connect::start_engine,
            commands::connect::stop_engine,
            commands::connect::restart_engine,
            commands::connect::repair_ports,
            commands::connect::apply_config,
            commands::connect::engine_status,
            commands::connect::get_proxy_groups,
            commands::connect::select_proxy,
            commands::connect::get_node_candidates,
            commands::connect::select_node,
            commands::connect::select_node_auto,
            commands::connect::get_subscription_nodes,
            commands::connect::test_subscription_nodes,
            commands::connect::cancel_node_test,
            commands::connect::test_proxy_delay,
            commands::analytics::get_analytics,
            commands::analytics::get_ai_exposure,
            commands::analytics::set_ai_domains,
            commands::connect::get_campus_status,
            commands::connect::set_campus_override,
            commands::connect::campus_override,
            commands::connect::refresh_campus,
            commands::subscription::import_subscription,
            commands::subscription::add_subscription,
            commands::subscription::select_subscription,
            commands::subscription::delete_subscription,
            commands::subscription::test_subscription,
            commands::subscription::refresh_subscription,
            commands::subscription::get_subscription,
            commands::vpn::detect_vpn_binary,
            commands::vpn::start_vpn,
            commands::vpn::stop_vpn,
            commands::vpn::vpn_status,
            commands::vpn::test_vpn_connection,
            commands::vpn::answer_vpn_auth,
            commands::vpn::clear_vpn_session,
            commands::vpn::analyze_vpn_logs,
            commands::vpn::test_ssh,
            commands::system::inspect_environment,
            commands::system::disable_proxy_startup,
            commands::system::open_startup_settings,
            commands::system::get_snapshot,
            commands::system::get_system_info,
            commands::system::install_helper,
            commands::system::uninstall_helper,
            commands::system::set_system_proxy,
            commands::system::get_autostart,
            commands::system::set_autostart,
            commands::system::get_logs,
            commands::system::clear_logs,
            commands::system::open_path,
            commands::update::check_update,
            commands::update::download_update,
            commands::update::skip_update_version,
            commands::system::export_diagnostics,
            commands::system::sync_subscription,
            commands::system::detect_campus_now,
        ])
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(err) => {
            log::error!("构建 LabVPN 失败: {err}");
            eprintln!("构建 LabVPN 失败: {err}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // macOS：点击 Dock 图标时若没有可见窗口（窗口被关闭按钮隐藏到托盘/菜单栏），
        // 重新显示主窗口。没有这段处理时，窗口隐藏后点 Dock 图标会“没反应”。
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen {
            has_visible_windows,
            ..
        } = &event
        {
            if !*has_visible_windows {
                show_main_window(app);
            }
        }
        // 登录窗口的取消和销毁需要主线程。先延迟退出，释放事件循环再等连接锁。
        if EXIT_CLEANED.load(Ordering::Acquire) {
            return;
        }
        match event {
            RunEvent::ExitRequested { api, code, .. } if code != Some(tauri::RESTART_EXIT_CODE) => {
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                api.prevent_exit();
                if state.exiting.swap(true, Ordering::AcqRel) {
                    return;
                }
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    shutdown(&handle).await;
                    handle.exit(code.unwrap_or(0));
                });
            }
            // 系统直接退出或 Tauri 强制重启时没有下一轮事件。
            RunEvent::Exit | RunEvent::ExitRequested { .. } => {
                tauri::async_runtime::block_on(shutdown(app))
            }
            _ => {}
        }
    });
}

async fn shutdown(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.exiting.store(true, Ordering::Release);
        match tokio::time::timeout(
            std::time::Duration::from_secs(15),
            services::orchestrator::disconnect(state.inner()),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => state
                .logs
                .error("shutdown", format!("退出清理未完成，下次启动将重试：{err}")),
            Err(_) => state
                .logs
                .warn("shutdown", "退出清理超过 15 秒，下次启动将重试"),
        }
    }
    EXIT_CLEANED.store(true, Ordering::Release);
}

/// 屏幕放不下默认窗口时缩小到可用区域，避免标题栏和按钮落在屏幕外。
fn fit_to_screen(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let monitor = match window.current_monitor()? {
        Some(monitor) => Some(monitor),
        None => window.primary_monitor()?,
    };
    let (Some(monitor), Some(config)) = (monitor, window.config().app.windows.first()) else {
        return Ok(());
    };
    let physical = |size: f64| (size * monitor.scale_factor()) as u32;
    let frame = if cfg!(target_os = "linux") {
        // 窗口显示前拿不到边框大小，按常见的标题栏高度估算。
        PhysicalSize::new(0, physical(40.0))
    } else {
        let (inner, outer) = (window.inner_size()?, window.outer_size()?);
        PhysicalSize::new(
            outer.width.saturating_sub(inner.width),
            outer.height.saturating_sub(inner.height),
        )
    };
    let area = monitor.work_area();
    let wanted = (physical(config.width), physical(config.height));
    let (width, left) = fit(wanted.0, frame.width, area.size.width);
    let (height, top) = fit(wanted.1, frame.height, area.size.height);
    if (width, height) == wanted {
        return Ok(());
    }
    // 最小尺寸不降下来，系统会把窗口又撑回去。
    let least = |min: Option<f64>, fitted: u32| fitted.min(physical(min.unwrap_or_default()));
    window.set_min_size(Some(PhysicalSize::new(
        least(config.min_width, width),
        least(config.min_height, height),
    )))?;
    window.set_size(PhysicalSize::new(width, height))?;
    window.set_position(PhysicalPosition::new(
        area.position.x + left,
        area.position.y + top,
    ))
}

/// 一个方向上放得下的内容大小，以及居中后离可用区域边缘的距离。
fn fit(wanted: u32, frame: u32, available: u32) -> (u32, i32) {
    let size = wanted.min(available.saturating_sub(frame));
    (size, (available.saturating_sub(size + frame) / 2) as i32)
}

/// 显示主窗口，托盘、Dock 图标和第二次启动都走这里。
pub(crate) fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // show() 对已隐藏窗口有效；unminimize() 处理最小化；最后 set_focus 激活应用
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.set_always_on_top(false);
    } else if let Some(state) = app.try_state::<AppState>() {
        state.logs.warn(
            "window",
            "主窗口不存在，无法显示：请从托盘菜单退出后重新打开 LabVPN",
        );
    }
}

/// 启动只恢复残留状态；登录启动和手动启动都等待用户连接。
fn spawn_startup_tasks(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let _operation = state.connection_operation.lock().await;
        if !state.startup_ready.load(Ordering::Acquire) {
            let _ = services::startup::recover(state.inner()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn window_shrinks_only_when_the_screen_is_too_small() {
        // 1920×1080：保持默认大小并居中
        assert_eq!(fit(1200, 16, 1920), (1200, 352));
        assert_eq!(fit(800, 39, 1040), (800, 100));
        // 1366×768 的旧笔记本，任务栏占 40：高度放不下
        assert_eq!(fit(1200, 16, 1366), (1200, 75));
        assert_eq!(fit(800, 39, 728), (689, 0));
        // 1920×1080 放大 150%：物理像素，任务栏占 72
        assert_eq!(fit(1800, 22, 1920), (1800, 49));
        assert_eq!(fit(1200, 56, 1008), (952, 0));
    }
}
