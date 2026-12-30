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

    fn free(self) -> bool {
        match self {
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
    // 已确认退出后只复查端口，不再使用旧 PID。
    #[serde(default)]
    exited: bool,
}

pub(super) fn cleanup_error(detail: impl Into<String>) -> CommandError {
    CommandError::new(
        "cleanup",
        "后台程序未完全关闭，请重试 / Cleanup incomplete, please retry",
    )
    .with_detail(detail)
}

/// Windows 子进程必须先加入 Job，再对外报告启动成功。
pub(super) fn supervise(child: &Child) -> std::io::Result<()> {
    #[cfg(windows)]
    platform::sidecar::assign_job(child.raw_handle().ok_or(std::io::ErrorKind::NotFound)?)?;
    #[cfg(not(windows))]
    let _ = child;
    Ok(())
}

/// 记录绝对路径，恢复时还要独立核对操作系统报告的映像和启动参数。
pub(super) fn register(
    child: &Child,
    path: &Path,
    binary: &Path,
    listeners: Vec<Listener>,
) -> CmdResult<()> {
    supervise(child)?;
    let record = Record {
        pid: child
            .id()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?,
        binary: binary.canonicalize()?,
        listeners,
        exited: false,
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
            return verify(label, pid, listeners).await;
        }
    }
    Err(cleanup_error(format!(
        "{label} PID={pid} ports={listeners:?}"
    )))
}

pub(super) async fn verify(label: &str, pid: u32, listeners: &[Listener]) -> CmdResult<()> {
    if timeout(Duration::from_secs(2), async {
        while !listeners.iter().all(|listener| listener.free()) {
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .is_err()
    {
        return Err(cleanup_error(format!(
            "{label} PID={pid} ports={listeners:?}"
        )));
    }
    Ok(())
}

pub(super) fn remove(path: &Path) -> CmdResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(cleanup_error(format!(
            "删除临时文件失败 / Could not remove temporary file: {err}"
        ))),
    }
}

/// 短任务没有常驻的管理器。即使退出后端口未释放，也必须保留核验信息。
pub(super) async fn terminate_recorded(
    child: &mut Child,
    label: &str,
    pid: u32,
    listeners: &[Listener],
    path: &Path,
) -> CmdResult<()> {
    terminate(child, label, pid, &[]).await?;
    if let Err(error) = verify(label, pid, listeners).await {
        save_record(
            path,
            &Record {
                pid,
                binary: PathBuf::new(),
                listeners: listeners.to_vec(),
                exited: true,
            },
        )?;
        return Err(error);
    }
    remove(path)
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
        Err(err) => return Err(cleanup_error(format!("{file}: {err}"))),
    };
    let mut record = match serde_json::from_str::<Record>(&text) {
        Ok(record) => record,
        Err(_) => match (text.trim().parse::<u32>(), legacy_binary) {
            (Ok(pid), Some(binary)) => Record {
                pid,
                binary: binary.into(),
                listeners: vec![],
                exited: false,
            },
            _ => return remove(&path),
        },
    };
    let pid = record.pid;
    let process = if vpn { "fdu-connect" } else { "mihomo" };
    let label = format!("{process} ({file})");
    let listeners = &record.listeners;
    if !record.exited {
        let root = dir.to_owned();
        let binary = record.binary.clone();
        let retired = tokio::task::spawn_blocking(move || {
            platform::sidecar::retire(pid, &binary, &root, vpn)
        })
        .await
        .map_err(|_| cleanup_error(format!("{label} PID={pid} ports={listeners:?}")))?
        .map_err(|err| cleanup_error(format!("{label} PID={pid} ports={listeners:?}: {err}")))?;
        if !retired {
            return remove(&path);
        }
        record.exited = true;
        save_record(&path, &record)?;
    }
    verify(&label, pid, listeners).await?;
    remove(&path)
}

fn save_record(path: &Path, record: &Record) -> CmdResult<()> {
    super::engine::write_private_file(path, &serde_json::to_vec(record)?, true)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn retry_checks_the_same_port_without_using_the_dead_pid() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("login-test.pid");
        let record = Record {
            binary: std::env::current_exe().unwrap(),
            pid: std::process::id(),
            listeners: vec![Listener::local(port)],
            exited: true,
        };
        save_record(&path, &record).unwrap();
        let err = recover(&dir, "login-test.pid", None, true)
            .await
            .unwrap_err();
        assert_eq!(err.code, "cleanup");
        let detail = err.detail.unwrap();
        for value in [
            "login-test.pid".into(),
            record.pid.to_string(),
            port.to_string(),
        ] {
            assert!(detail.contains(&value));
        }
        assert!(path.exists());
        drop(held);
        recover(&dir, "login-test.pid", None, true).await.unwrap();
        assert!(!path.exists());
        std::fs::remove_dir(dir).unwrap();
    }
}
