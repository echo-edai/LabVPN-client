//! aTrust 登录窗口：打开学校的统一认证页面，截留一次性回调地址交给 fdu-connect。
//!
//! 回调里的授权码只能兑换一次。登录窗口一旦访问了网关，授权码就会失效，
//! fdu-connect 随后的兑换必然被拒绝，因此回调请求不能从窗口发出。

use std::sync::Arc;

use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const BLANK_PAGE: &str = "about:blank";

/// 登录窗口访问一个地址前的判断结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visit {
    /// 登录完成：交还回调地址，窗口不访问网关
    Callback,
    Allow,
    Deny,
}

/// 打开登录窗口。
///
/// `finish` 在截留到回调时收到 `Some(地址)`，用户关闭窗口时收到 `None`；可能被多次调用，
/// 由调用方只采用第一次结果。
pub(super) fn open(
    app: &AppHandle,
    label: String,
    login: Url,
    classify: impl Fn(&Url) -> Visit + Send + Sync + 'static,
    finish: impl Fn(Option<String>) + Send + Sync + 'static,
) -> tauri::Result<WebviewWindow> {
    let finish = Arc::new(finish);
    let captured = Arc::clone(&finish);
    let visit = Arc::new(move |url: &Url| {
        let visit = classify(url);
        if visit == Visit::Callback {
            captured(Some(url.to_string()));
        }
        visit
    });

    let on_navigation = Arc::clone(&visit);
    let on_popup = Arc::clone(&visit);
    let popup_app = app.clone();
    let popup_label = label.clone();
    // Windows 先打开空白页，装好请求拦截后再加载登录页
    #[cfg(windows)]
    let first_page = Url::parse(BLANK_PAGE).map_err(tauri::Error::InvalidUrl)?;
    #[cfg(not(windows))]
    let first_page = login;
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(first_page))
        .title("aTrust · LabVPN")
        .inner_size(1040.0, 740.0)
        .center()
        .incognito(true)
        .on_navigation(move |url| url.as_str() == BLANK_PAGE || on_navigation(url) == Visit::Allow)
        .on_new_window(move |url, _features| {
            if on_popup(&url) == Visit::Allow {
                if let Some(window) = popup_app.get_webview_window(&popup_label) {
                    let _ = window.navigate(url);
                }
            }
            NewWindowResponse::Deny
        })
        .build()?;
    #[cfg(windows)]
    {
        crate::platform::capture_page_requests(&window, move |url| visit(url) == Visit::Callback)?;
        window.navigate(login)?;
    }
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
        ) {
            finish(None);
        }
    });
    Ok(window)
}
