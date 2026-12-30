//! 事件名常量与发送辅助。

use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// 引擎状态变化
pub const ENGINE_STATUS: &str = "engine://status";
/// 校内 VPN 状态变化
pub const VPN_STATUS: &str = "vpn://status";
/// 双校模式下同济连接独立更新。
pub const TONGJI_STATUS: &str = "vpn://tongji";
/// 主窗口需要用户输入 aTrust 二次验证码。
pub const VPN_AUTH: &str = "vpn://auth";
/// 当前验证码请求已结束。
pub const VPN_AUTH_DONE: &str = "vpn://auth-done";
/// 校园网检测结果变化
pub const CAMPUS_STATUS: &str = "campus://status";
/// 一个节点测速完成。
pub const NODE_DELAY: &str = "nodes://delay";
/// 配置已保存，无内容。界面据此重新读取。
pub const CONFIG_CHANGED: &str = "config://changed";
/// 实时流量
pub const TRAFFIC: &str = "traffic://update";
/// 代理组选中项变化
pub const PROXY_SELECTED: &str = "proxy://selected";
/// 从托盘连接成功，附带连接结果
pub const TRAY_CONNECTED: &str = "tray://connected";
/// 从托盘发起的操作失败，附带错误
pub const TRAY_FAILED: &str = "tray://failed";
/// 主窗口打开设置页
pub const NAVIGATE_SETTINGS: &str = "navigate://settings";

/// 发送事件（失败仅记录日志，不影响主流程）。
pub fn emit<T: Serialize + Clone>(app: &AppHandle, event: &str, payload: T) {
    if let Err(err) = app.emit(event, payload) {
        log::warn!("发送事件 {event} 失败: {err}");
    }
}
