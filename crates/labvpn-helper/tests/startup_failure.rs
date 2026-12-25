//! helper 以隐藏窗口提权启动，标准错误没有人能看到，失败原因必须写进日志。

use std::process::Command;

#[test]
fn startup_failure_is_written_to_the_helper_log() {
    let dir = std::env::temp_dir().join(format!("labvpn helper {}", std::process::id()));
    let workdir = dir.join("work dir");
    std::fs::create_dir_all(&dir).unwrap();
    let token = dir.join("helper.token");
    std::fs::write(&token, "0123456789abcdef").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_labvpn-helper"))
        .arg("serve")
        .arg("--token-file")
        .arg(&token)
        .arg("--workdir")
        .arg(&workdir)
        .arg("--core")
        .arg(dir.join("missing-core"))
        .output()
        .unwrap();

    assert!(!output.status.success());
    let log = std::fs::read_to_string(workdir.join("helper.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        log.contains("[ERROR]") && log.contains("missing-core"),
        "日志没有记录原因：{log:?}"
    );
}
