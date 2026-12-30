//! 托管进程的登记、有限等待与崩溃恢复。复用服务不在此登记。

use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Child;
use tokio::time::{sleep, timeout};

use crate::error::{CmdResult, CommandError};
use crate::platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Listener {
    Tcp(SocketAddr),
    Udp(SocketAddr),
}

impl Listener {
    pub(super) fn local(port: u16) -> Self {
        Self::Tcp(([127, 0, 0, 1], port).into())
    }

    async fn free(self) -> bool {
        match self {
            // 登记是本地文件，不能据此向任意远端发起连接。
            // 只看还有没有人监听，系统稍后才放开端口不算残留。
            Self::Tcp(addr) if addr.ip().is_loopback() => {
                super::ports::available_at(addr, true).await.is_ok()
            }
            Self::Tcp(addr) => platform::probe_tcp_listener(addr).is_ok(),
            Self::Udp(addr) => UdpSocket::bind(addr).is_ok(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    pid: u32,
    binary: PathBuf,
    listeners: Vec<Listener>,
}

pub(super) fn cleanup_error(detail: impl Into<String>) -> CommandError {
    CommandError::new(
        "cleanup",
        "后台程序未完全关闭，请重试 / Cleanup incomplete, please retry",
    )
    .with_detail(detail)
}

/// Job 不可用时保留子进程本身的错误，仍可通过私有 PID 登记回收。
pub(super) fn supervise(child: &Child) {
    #[cfg(windows)]
    if let Err(err) = child
        .raw_handle()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
        .and_then(platform::sidecar::assign_job)
    {
        super::logs::cleanup_warning(format!(
            "加入 Windows Job 失败 PID={:?}，继续使用进程登记：{err}",
            child.id()
        ));
    }
    #[cfg(not(windows))]
    let _ = child;
}

/// 记录绝对路径，恢复时还要独立核对操作系统报告的映像和启动参数。
pub(super) fn register(
    child: &Child,
    path: &Path,
    binary: &Path,
    listeners: Vec<Listener>,
) -> CmdResult<()> {
    supervise(child);
    let record = Record {
        pid: child
            .id()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?,
        binary: binary.canonicalize()?,
        listeners,
    };
    save_record(path, &record)
}

/// 持有句柄时只操作该句柄。超时仍保留登记，供下一轮清理。
pub(super) async fn terminate(
    child: &mut Child,
    label: &str,
    pid: u32,
    listeners: &[Listener],
) -> CmdResult<()> {
    for _ in 0..2 {
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.start_kill();
        }
        if matches!(
            timeout(Duration::from_secs(2), child.wait()).await,
            Ok(Ok(_))
        ) {
            verify(label, pid, listeners).await;
            return Ok(());
        }
    }
    if !matches!(child.try_wait(), Ok(None)) {
        super::logs::cleanup_warning(format!("{label} PID={pid} 未确认仍在运行，跳过"));
        return Ok(());
    }
    Err(cleanup_error(format!(
        "{label} PID={pid} ports={listeners:?}"
    )))
}

pub(super) async fn verify(label: &str, pid: u32, listeners: &[Listener]) {
    if timeout(Duration::from_secs(2), async {
        for listener in listeners {
            while !listener.free().await {
                sleep(Duration::from_millis(40)).await;
            }
        }
    })
    .await
    .is_err()
    {
        super::logs::cleanup_warning(format!(
            "{label} PID={pid} 已退出，端口仍不可用：{listeners:?}"
        ));
    }
}

pub(super) fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            super::logs::cleanup_warning(format!("删除临时文件失败 {}：{err}", path.display()));
        }
    }
}

/// 进程退出后立即作废登记，端口占用由下一次连接单独检查。
pub(super) async fn terminate_recorded(
    child: &mut Child,
    label: &str,
    pid: u32,
    listeners: &[Listener],
    path: &Path,
) -> CmdResult<()> {
    terminate(child, label, pid, &[]).await?;
    remove(path);
    verify(label, pid, listeners).await;
    Ok(())
}

/// 兼容旧版纯数字 PID。无法证明归属的同名进程不接管。
pub(super) async fn recover(
    dir: &Path,
    file: &str,
    legacy_binary: Option<&Path>,
    vpn: bool,
) -> CmdResult<()> {
    let path = dir.join(file);
    let text = match std::fs::read_to_string(&path) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            super::logs::cleanup_warning(format!("无法读取进程登记 {file}：{err}"));
            return Ok(());
        }
    };
    let record = match serde_json::from_str::<Record>(&text) {
        Ok(record) => record,
        Err(_) => match (text.trim().parse::<u32>(), legacy_binary) {
            (Ok(pid), Some(binary)) => Record {
                pid,
                binary: binary.into(),
                listeners: vec![],
            },
            _ => {
                super::logs::cleanup_warning(format!("进程登记无效，跳过 {file}"));
                remove(&path);
                return Ok(());
            }
        },
    };
    let pid = record.pid;
    let process = if vpn { "fdu-connect" } else { "mihomo" };
    let label = format!("{process} ({file})");
    let listeners = &record.listeners;
    let root = dir.to_owned();
    let binary = record.binary;
    // 取消不会中断阻塞系统调用。下一轮恢复须等待上一次核验结束。
    static RETIRING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let guard = RETIRING.lock().await;
    let retired = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        platform::sidecar::retire(pid, &binary, &root, vpn)
    })
    .await;
    match &retired {
        Ok(Err(err)) => {
            return Err(cleanup_error(format!(
                "{label} PID={pid} ports={listeners:?}: {err}"
            )))
        }
        Ok(Ok(false)) => super::logs::cleanup_warning(format!(
            "{label} PID={pid} 已退出或无法确认归属，丢弃登记"
        )),
        Err(err) => super::logs::cleanup_warning(format!("{label} PID={pid} 无法核对身份：{err}")),
        Ok(Ok(true)) => {}
    }
    remove(&path);
    if matches!(retired, Ok(Ok(true))) {
        verify(&label, pid, listeners).await;
    }
    Ok(())
}

fn save_record(path: &Path, record: &Record) -> CmdResult<()> {
    super::engine::write_private_file(path, &serde_json::to_vec(record)?, true)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn released_process_does_not_own_rebound_port() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ports = [Listener::local(held.local_addr().unwrap().port())];
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("login-test.pid");
        let exe = std::env::current_exe().unwrap();
        let mut child = tokio::process::Command::new(&exe)
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        register(&child, &path, &exe, ports.to_vec()).unwrap();
        child.wait().await.unwrap();
        terminate_recorded(&mut child, "test", pid, &ports, &path)
            .await
            .unwrap();
        assert!(!path.exists());
        assert!(held.local_addr().is_ok());
        std::fs::remove_dir(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn port_held_by_the_system_counts_as_released() {
        let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let held = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        assert!(super::super::ports::lingering(held.local_addr().unwrap().port()).await);
        assert!(
            Listener::local(held.local_addr().unwrap().port())
                .free()
                .await
        );
        assert!(
            !Listener::local(server.local_addr().unwrap().port())
                .free()
                .await
        );
    }

    #[tokio::test]
    async fn recovery_discards_system_pid() {
        #[cfg(windows)]
        let pid = 4;
        #[cfg(unix)]
        let Some(pid) = system_pid() else {
            return;
        };
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.pid");
        std::fs::write(&path, pid.to_string()).unwrap();
        let exe = std::env::current_exe().unwrap();
        recover(&dir, "test.pid", Some(&exe), false).await.unwrap();
        assert!(!path.exists());
        std::fs::remove_dir(dir).unwrap();
    }

    #[cfg(unix)]
    fn system_pid() -> Option<u32> {
        // 只选操作系统的守护进程，容器中可能没有。
        let output = std::process::Command::new("ps")
            .args(["-x", "-U", "root", "-o", "uid=,pid=,comm="])
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                if fields.next()? != "0" {
                    return None;
                }
                let pid = fields.next()?.parse::<u32>().ok()?;
                let name = Path::new(fields.next()?).file_name()?.to_str()?;
                (pid > 1
                    && matches!(
                        name,
                        "logd"
                            | "syslogd"
                            | "kthreadd"
                            | "systemd-journal"
                            | "systemd-journald"
                            | "cron"
                    ))
                .then_some(pid)
            })
    }
}
