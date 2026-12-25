//! 主程序退出（包括崩溃或被安装程序结束）后，提权的 helper 不能残留。
#![cfg(windows)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn helper_exits_together_with_its_parent() {
    let dir = std::env::temp_dir().join(format!("labvpn parent {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let token = dir.join("helper.token");
    std::fs::write(&token, "0123456789abcdef").unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let mut parent = Command::new("ping")
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let helper_path = env!("CARGO_BIN_EXE_labvpn-helper");
    let mut helper = Command::new(helper_path)
        .args(["serve", "--port", &port.to_string()])
        .args(["--parent-pid", &parent.id().to_string()])
        .arg("--token-file")
        .arg(&token)
        .arg("--workdir")
        .arg(&dir)
        .arg("--core")
        .arg(helper_path)
        .spawn()
        .unwrap();

    let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "等待超时：{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait("helper 开始监听", &mut || {
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    assert!(
        helper.try_wait().unwrap().is_none(),
        "主程序仍在时应继续运行"
    );

    parent.kill().unwrap();
    parent.wait().unwrap();
    wait("helper 退出", &mut || {
        helper.try_wait().unwrap().is_some()
    });
    let _ = std::fs::remove_dir_all(&dir);
}
