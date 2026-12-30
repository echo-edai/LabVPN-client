//! 主程序卸载服务时只传 `uninstall`，不能再要求其他参数。
#![cfg(unix)]

use std::process::Command;

#[test]
fn uninstall_only_asks_for_permission() {
    // 以 root 运行会真的卸载本机的服务。
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_labvpn-helper"))
        .arg("uninstall")
        .output()
        .unwrap();
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(reason.contains("需要管理员权限"), "{reason}");
}
