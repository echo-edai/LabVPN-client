//! 独立的低权限测速核心。只接受本地缓存的节点，不加载订阅的其他顶层配置。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use labvpn_core::subscription::Catalog;
use tokio::process::{Child, Command};

use super::super::{
    child::{self, Listener},
    engine,
    mihomo_api::MihomoApi,
    ports,
};
use crate::{
    error::{CmdResult, CommandError},
    paths::AppPaths,
};

pub(super) struct Temporary {
    dir: PathBuf,
    child: Child,
    pid: u32,
    listener: Listener,
    pub api: MihomoApi,
}

pub(crate) async fn recover(paths: &AppPaths, binary: Option<&Path>) -> CmdResult<()> {
    let dir = paths.data_dir.join("node-test");
    if dir.is_symlink() {
        return Err(CommandError::new(
            "io",
            "拒绝跟随测速目录链接 / Unsafe test directory",
        ));
    }
    engine::cleanup_stale_core(&dir, binary).await?;
    clear(&dir)
}

fn clear(dir: &Path) -> CmdResult<()> {
    if !dir.exists() {
        return Ok(());
    }
    engine::secure_remove(&dir.join("config.yaml"));
    std::fs::remove_dir_all(dir)
        .map_err(|err| CommandError::new("io", format!("mihomo 测速目录 / test directory: {err}")))
}

impl Temporary {
    pub(super) async fn start(
        dir: PathBuf,
        binary: &Path,
        catalog: &Catalog,
        interface: Option<&str>,
        dns: &labvpn_core::config::DnsConfig,
    ) -> CmdResult<Self> {
        let port = ports::free_port(&[])?;
        let secret = uuid::Uuid::new_v4().to_string();
        let config = dir.join("config.yaml");
        let yaml = catalog.test_config(port, &secret, interface, dns)?;
        std::fs::create_dir_all(&dir)?;
        let spawn = || -> CmdResult<Child> {
            engine::write_private_file(&config, yaml.as_bytes(), true)?;
            let mut command = Command::new(binary);
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            Ok(command
                .arg("-d")
                .arg(&dir)
                .arg("-f")
                .arg(&config)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?)
        };
        let mut child = match spawn() {
            Ok(child) => child,
            Err(err) => {
                clear(&dir)?;
                return Err(err);
            }
        };
        let pid = child.id().unwrap_or_default();
        let listener = Listener::local(port);
        if let Err(err) = child::register(&child, &dir.join("mihomo.pid"), binary, vec![listener]) {
            child::terminate(&mut child, "mihomo", pid, &[]).await?;
            clear(&dir)?;
            return Err(err);
        }
        Ok(Self {
            dir,
            child,
            pid,
            listener,
            api: MihomoApi::new(port, secret),
        })
    }

    pub(super) async fn ready(&mut self) -> CmdResult<()> {
        let ready = tokio::time::timeout(Duration::from_secs(10), async {
            while matches!(self.child.try_wait(), Ok(None)) {
                if self.api.version().await.is_ok() {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            false
        })
        .await;
        if !matches!(ready, Ok(true)) {
            return Err(CommandError::new(
                "nodes",
                "测速程序未就绪 / Node test process did not become ready",
            ));
        }
        engine::secure_remove(&self.dir.join("config.yaml"));
        Ok(())
    }

    pub(super) async fn stop(mut self) -> CmdResult<()> {
        child::terminate_recorded(
            &mut self.child,
            "mihomo",
            self.pid,
            &[self.listener],
            &self.dir.join("mihomo.pid"),
        )
        .await?;
        if let Err(err) = clear(&self.dir) {
            super::super::logs::cleanup_warning(err.to_string());
        }
        Ok(())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // 调用方任务异常结束时 kill_on_drop 兜底，保留 PID 登记供下一次核验。
        engine::secure_remove(&self.dir.join("config.yaml"));
    }
}
