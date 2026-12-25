//! WebView2 页面请求拦截（仅 Windows）。

use tauri::{Url, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, ICoreWebView2Environment, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
};
use webview2_com::{take_pwstr, WebResourceRequestedEventHandler};
use windows::core::{w, Result, PWSTR};

/// 在页面请求发出前检查地址；`capture` 返回 `true` 的请求由本机应答，不会离开电脑。
///
/// 服务器重定向触发导航事件时，WebView2 可能已经并行请求了目标地址，
/// 只取消导航不能保证请求没有发出。
pub fn capture_page_requests(
    window: &WebviewWindow,
    capture: impl Fn(&Url) -> bool + Send + 'static,
) -> tauri::Result<()> {
    window.with_webview(move |webview| {
        if let Err(err) = install(&webview.controller(), webview.environment(), capture) {
            log::error!("安装登录窗口请求拦截失败：{err}");
        }
    })
}

fn install(
    controller: &ICoreWebView2Controller,
    environment: ICoreWebView2Environment,
    capture: impl Fn(&Url) -> bool + 'static,
) -> Result<()> {
    // SAFETY：`with_webview` 保证在创建 WebView 的线程上执行，COM 对象在窗口存续期间有效。
    unsafe {
        let webview = controller.CoreWebView2()?;
        webview
            .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT)?;
        let mut token = 0;
        webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                let captured = Url::parse(&take_pwstr(uri)).is_ok_and(|url| capture(&url));
                if captured {
                    let response = environment.CreateWebResourceResponse(
                        None,
                        204,
                        w!("No Content"),
                        w!(""),
                    )?;
                    args.SetResponse(&response)?;
                }
                Ok(())
            })),
            &mut token,
        )
    }
}
