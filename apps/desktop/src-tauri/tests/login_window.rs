//! 用真实的 WebView2 验证登录窗口不会提前兑换一次性授权码（仅 Windows）。
#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use login_window::{open, Visit};

#[path = "../src/services/login_window.rs"]
mod login_window;
#[path = "../src/platform/webview2.rs"]
mod platform;

/// 模拟学校登录站点：登录表单提交后重定向到带一次性授权码的回调地址。
struct LoginSite {
    base: Url,
    /// 授权码被兑换（回调地址被访问）的次数
    redeemed: Arc<AtomicUsize>,
}

impl LoginSite {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let redeemed = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&redeemed);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let counter = Arc::clone(&counter);
                std::thread::spawn(move || answer(stream, &counter));
            }
        });
        Self { base, redeemed }
    }
}

fn answer(mut stream: TcpStream, redeemed: &AtomicUsize) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    eprintln!("[站点] {}", line.trim());
    let path = line.split_whitespace().nth(1).unwrap_or("/");
    let page =
        "<form method=post action=/submit></form><script>document.forms[0].submit()</script>";
    let (status, headers, body) = if path.starts_with("/callback") {
        redeemed.fetch_add(1, Ordering::SeqCst);
        ("200 OK", "", "ok")
    } else if path.starts_with("/submit") {
        ("302 Found", "Location: /callback?code=once\r\n", "")
    } else if path.starts_with("/login") {
        ("200 OK", "Content-Type: text/html\r\n", page)
    } else {
        ("404 Not Found", "", "")
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn classify(base: &Url, url: &Url) -> Visit {
    if url.origin() != base.origin() {
        Visit::Deny
    } else if url.path() == "/callback" {
        Visit::Callback
    } else {
        Visit::Allow
    }
}

/// 运行真实窗口直到截留回调，再多等一会儿，让可能已并行发出的请求到达站点。
fn capture(
    site: &LoginSite,
    open: impl FnOnce(&AppHandle, Url, mpsc::Sender<Option<String>>) -> tauri::Result<WebviewWindow>,
) -> Option<String> {
    let app = tauri::Builder::default()
        .any_thread()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let (sender, receiver) = mpsc::channel();
    open(app.handle(), site.base.join("login").unwrap(), sender).unwrap();
    let handle = app.handle().clone();
    let result = Arc::new(Mutex::new(None));
    let captured = Arc::clone(&result);
    let started = Instant::now();
    std::thread::spawn(move || {
        let value = receiver
            .recv_timeout(Duration::from_secs(60))
            .ok()
            .flatten();
        eprintln!("[窗口] {:?} 截留 {value:?}", started.elapsed());
        *captured.lock().unwrap() = value;
        std::thread::sleep(Duration::from_secs(3));
        handle.exit(0);
    });
    app.run_return(|_, _| {});
    let value = result.lock().unwrap().take();
    value
}

#[test]
#[ignore = "需要图形会话与 WebView2；由 CI 在 Windows 上单独执行"]
fn one_time_code_is_left_for_the_vpn_core() {
    let site = LoginSite::start();
    let base = site.base.clone();
    let callback = capture(&site, |app, login, sender| {
        open(
            app,
            "login".into(),
            login,
            move |url| classify(&base, url),
            move |value| {
                let _ = sender.send(value);
            },
        )
    });
    assert_eq!(
        callback,
        Some(site.base.join("callback?code=once").unwrap().to_string())
    );
    assert_eq!(
        site.redeemed.load(Ordering::SeqCst),
        0,
        "授权码被登录窗口提前兑换"
    );
}

/// 对照组（仅用于确认根因，验证后移除）：只取消导航，不拦截请求。
#[test]
#[ignore = "对照实验"]
fn cancelling_navigation_alone_still_redeems_the_code() {
    let site = LoginSite::start();
    let base = site.base.clone();
    let callback = capture(&site, |app, login, sender| {
        WebviewWindowBuilder::new(app, "control", WebviewUrl::External(login))
            .incognito(true)
            .on_navigation(move |url| {
                if classify(&base, url) == Visit::Callback {
                    eprintln!("[窗口] NavigationStarting 取消 {url}");
                    let _ = sender.send(Some(url.to_string()));
                    return false;
                }
                true
            })
            .build()
    });
    assert!(callback.is_some());
    let redeemed = site.redeemed.load(Ordering::SeqCst);
    eprintln!("[对照] 授权码被登录窗口兑换 {redeemed} 次");
    assert!(redeemed > 0);
}
