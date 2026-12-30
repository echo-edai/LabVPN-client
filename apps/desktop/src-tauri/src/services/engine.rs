//! 代理引擎生命周期管理（直接子进程 / 特权 helper 两种模式）。

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use labvpn_core::conn_log;
use labvpn_core::generator::GeneratedConfig;
use labvpn_core::ipc::Command as HelperCommand;
use labvpn_core::rules::import::Profile;
use labvpn_core::rules::names;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use super::child::{self, Listener};
use super::rule_runtime::{ExpectedImport, ImportState, ImportStatus};
use crate::dto::{EngineStatus, ProxyGroupInfo};
use crate::error::{CmdResult, CommandError};
use crate::events;
use crate::services::helper;
use crate::services::logs::LogStore;
use crate::services::mihomo_api::{traffic_point, Forwarding, MihomoApi};
use crate::state::AppState;

/// 引擎运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineMode {
    /// TUN 全流量（需要 helper）
    Tun,
    /// 系统代理（用户态核心）
    SystemProxy,
}

impl EngineMode {
    /// 稳定标识。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tun => "tun",
            Self::SystemProxy => "systemProxy",
        }
    }
}

/// 启动请求。
pub struct StartRequest {
    /// 生成的配置
    pub generated: GeneratedConfig,
    /// 本次生成配置对应的导入档案。
    pub imported_profile: Option<Arc<Profile>>,
    /// 运行模式
    pub mode: EngineMode,
    /// 直接模式下的核心路径
    pub core_path: Option<PathBuf>,
    /// 直接模式工作目录（TUN 模式由 helper 使用自己的工作目录）
    pub workdir: PathBuf,
    /// 直接模式配置文件路径
    pub config_path: PathBuf,
    /// helper 端口
    pub helper_port: u16,
    /// helper 令牌
    pub helper_token: String,
    /// 控制端口密钥
    pub controller_secret: String,
    /// 控制端口
    pub controller_port: u16,
    /// 混合端口
    pub mixed_port: u16,
    /// 附加资源（相对路径 -> 内容：订阅缓存、SSH 私钥）
    pub assets: Vec<(String, String)>,
    /// 连接开始时的断开代际；变化说明用户已取消
    pub epoch: u64,
}

struct Inner {
    status: EngineStatus,
    child: Option<Child>,
    pid_file: Option<PathBuf>,
    verify_ports: bool,
    api: Option<MihomoApi>,
    expected_import: Option<Arc<ExpectedImport>>,
    traffic_task: Option<tokio::task::JoinHandle<()>>,
    log_task: Option<tokio::task::JoinHandle<()>>,
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    conn_task: Option<tokio::task::JoinHandle<()>>,
    attached: bool,
    helper_port: u16,
    helper_token: String,
}

/// 引擎管理器。
pub struct EngineManager {
    app: AppHandle,
    logs: Arc<LogStore>,
    inner: Mutex<Inner>,
}

impl EngineManager {
    /// 创建管理器。
    pub fn new(app: AppHandle, logs: Arc<LogStore>, mixed_port: u16, controller_port: u16) -> Self {
        Self {
            app,
            logs,
            inner: Mutex::new(Inner {
                status: EngineStatus::idle(mixed_port, controller_port),
                child: None,
                pid_file: None,
                verify_ports: false,
                api: None,
                expected_import: None,
                traffic_task: None,
                log_task: None,
                stderr_task: None,
                conn_task: None,
                attached: false,
                helper_port: 0,
                helper_token: String::new(),
            }),
        }
    }

    /// 当前状态（顺带回收意外退出的子进程）。
    pub async fn status(&self) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        if !inner.attached {
            if let Some(child) = inner.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        inner.status.state = "error".to_string();
                        inner.status.running = false;
                        // 端口核验完成前保留 PID，便于清理失败时定位。
                        inner.status.last_error = Some(format!("核心进程已退出（{status}）"));
                    }
                    Ok(None) => {}
                    Err(err) => {
                        inner.status.last_error = Some(format!("查询核心状态失败: {err}"));
                    }
                }
            }
        }
        inner.status.clone()
    }

    /// 启动引擎（TUN 模式遇到瞬时路由冲突 `tun_not_ready` 时自动清理并重试一次）。
    pub async fn start(&self, request: StartRequest) -> CmdResult<EngineStatus> {
        match self.start_once(&request).await {
            Ok(status) => Ok(status),
            Err(err) if request.mode == EngineMode::Tun && err.code == "tun_not_ready" => {
                self.logs.warn(
                    "core",
                    "检测到 TUN 初始化路由冲突或就绪超时，清理残留路由后自动重试一次...",
                );
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.start_once(&request).await
            }
            Err(err) => Err(err),
        }
    }

    async fn start_once(&self, request: &StartRequest) -> CmdResult<EngineStatus> {
        let mut inner = self.inner.lock().await;
        let cancelled = || {
            let state = self.app.state::<AppState>();
            state.disconnect_epoch.current() != request.epoch
                || state.exiting.load(Ordering::Acquire)
        };
        if cancelled() {
            return Err(CommandError::cancelled());
        }
        if inner.status.running {
            return Ok(inner.status.clone());
        }
        if let Some(error) = self.cleanup_locked(&mut inner).await {
            return Err(CommandError::new("engine", error));
        }

        inner.status = EngineStatus {
            state: "starting".to_string(),
            mode: None,
            running: false,
            tun_enabled: false,
            helper_mode: request.mode == EngineMode::Tun,
            mixed_port: request.mixed_port,
            controller_port: request.controller_port,
            pid: None,
            started_at: None,
            last_error: None,
            warnings: request.generated.warnings.clone(),
        };
        self.emit_status(&inner.status);

        let api = MihomoApi::new(request.controller_port, request.controller_secret.clone());
        let yaml = request.generated.yaml.clone();
        inner.helper_port = request.helper_port;
        inner.helper_token = request.helper_token.clone();

        let asset_paths: Vec<String> = request
            .assets
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        let mut helper_session = None;
        let core_log_path = request.workdir.join("core.log");
        let core_log_offset = std::fs::metadata(&core_log_path)
            .map(|meta| meta.len())
            .unwrap_or(0);
        if request.mode == EngineMode::Tun {
            let assets: std::collections::BTreeMap<String, String> =
                request.assets.iter().cloned().collect();
            // 旧会话必须确认停止，才能启动新会话。
            helper::stop_core(request.helper_port, &request.helper_token).await?;
            let response = helper::request(
                request.helper_port,
                &request.helper_token,
                HelperCommand::StartCore {
                    config_yaml: yaml,
                    assets,
                },
            )
            .await;
            match response {
                Ok(response) => helper_session = response.status,
                Err(err) => {
                    inner.status.state = "error".to_string();
                    inner.status.last_error = Some(err.to_string());
                    self.emit_status(&inner.status);
                    let _ = self.cleanup_locked(&mut inner).await;
                    return Err(err);
                }
            }
            inner.status.pid = helper_session.as_ref().and_then(|status| status.pid);
            inner.attached = true;
            self.logs.info("core", "已通过特权 helper 启动 TUN 核心");
            // 尾部跟随 helper 的 core.log，把连接日志按分类写入日志页
            let conn_path = request.workdir.join("core.log");
            inner.conn_task = Some(spawn_connection_tail(
                Arc::clone(&self.logs),
                conn_path,
                core_log_offset,
            ));
        } else {
            let core_path = request.core_path.clone().ok_or_else(|| {
                CommandError::new(
                    "engine",
                    "找不到 mihomo 核心二进制，请先运行 `npm run sidecars` 或安装核心",
                )
            })?;
            // 清理上一次异常退出遗留的核心进程与含密码的配置
            cleanup_stale_core(&request.workdir, Some(&core_path)).await?;
            if let Err(err) = self.prepare_direct_workdir(
                &request.workdir,
                &request.config_path,
                &yaml,
                &request.assets,
            ) {
                self.cleanup_start_artifacts(
                    request.mode,
                    &request.config_path,
                    &request.workdir,
                    &asset_paths,
                );
                inner.status.state = "error".to_string();
                inner.status.last_error = Some(err.to_string());
                self.emit_status(&inner.status);
                return Err(err);
            }
            let mut core_command = Command::new(&core_path);
            core_command
                .arg("-d")
                .arg(&request.workdir)
                .arg("-f")
                .arg(&request.config_path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            {
                // GUI 应用启动控制台程序时不创建新窗口，避免黑框闪烁/抢焦点
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                core_command.creation_flags(CREATE_NO_WINDOW);
            }
            let mut child = match core_command.spawn() {
                Ok(child) => child,
                Err(err) => {
                    self.cleanup_start_artifacts(
                        request.mode,
                        &request.config_path,
                        &request.workdir,
                        &asset_paths,
                    );
                    let err = CommandError::new("engine", format!("启动核心失败: {err}"));
                    inner.status.state = "error".to_string();
                    inner.status.last_error = Some(err.to_string());
                    self.emit_status(&inner.status);
                    return Err(err);
                }
            };
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let logs = Arc::clone(&self.logs);
            inner.log_task = Some(tokio::spawn(async move {
                if let Some(stdout) = stdout {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        push_mihomo_line(&logs, &line);
                    }
                }
            }));
            let logs_err = Arc::clone(&self.logs);
            inner.stderr_task = Some(tokio::spawn(async move {
                if let Some(stderr) = stderr {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        push_mihomo_line(&logs_err, &line);
                    }
                }
            }));
            let pid = child.id();
            let pid_file = request.workdir.join("mihomo.pid");
            if let Err(err) = child::register(
                &child,
                &pid_file,
                &core_path,
                vec![
                    Listener::local(request.mixed_port),
                    Listener::local(request.controller_port),
                ],
            ) {
                child::terminate(&mut child, "mihomo", pid.unwrap_or_default(), &[]).await?;
                self.cleanup_start_artifacts(
                    request.mode,
                    &request.config_path,
                    &request.workdir,
                    &asset_paths,
                );
                return Err(err);
            }
            inner.pid_file = Some(pid_file);
            inner.child = Some(child);
            inner.status.pid = pid;
            self.logs.info(
                "core",
                format!(
                    "已启动核心 pid={} 端口={}",
                    pid.map(|value| value.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    request.mixed_port
                ),
            );
        }

        // 等待控制 API 就绪（最多 60s；首次启动可能需要加载 geodata）
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut version = None;
        let mut last_helper_check = Instant::now();
        while Instant::now() < deadline {
            if cancelled() {
                let _ = self.cleanup_locked(&mut inner).await;
                self.cleanup_start_artifacts(
                    request.mode,
                    &request.config_path,
                    &request.workdir,
                    &asset_paths,
                );
                return Err(CommandError::cancelled());
            }
            if let Some(child) = inner.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    let message = format!("核心启动失败（{status}），请查看日志");
                    inner.status.state = "error".to_string();
                    inner.status.last_error = Some(message.clone());
                    inner.status.running = false;
                    self.emit_status(&inner.status);
                    let _ = self.cleanup_locked(&mut inner).await;
                    self.cleanup_start_artifacts(
                        request.mode,
                        &request.config_path,
                        &request.workdir,
                        &asset_paths,
                    );
                    return Err(CommandError::new("engine", message));
                }
            } else if request.mode == EngineMode::Tun
                && last_helper_check.elapsed() >= Duration::from_millis(1500)
            {
                last_helper_check = Instant::now();
                if let Ok(resp) = helper::request_with_timeout(
                    request.helper_port,
                    &request.helper_token,
                    HelperCommand::Status,
                    Duration::from_secs(2),
                )
                .await
                {
                    if let Some(st) = resp.status {
                        if !st.running {
                            let message = st
                                .last_error
                                .unwrap_or_else(|| "特权核心启动失败，请查看运行日志".to_string());
                            inner.status.state = "error".to_string();
                            inner.status.last_error = Some(message.clone());
                            inner.status.running = false;
                            self.emit_status(&inner.status);
                            let _ = self.cleanup_locked(&mut inner).await;
                            self.cleanup_start_artifacts(
                                request.mode,
                                &request.config_path,
                                &request.workdir,
                                &asset_paths,
                            );
                            return Err(CommandError::new("engine", message));
                        }
                    }
                }
            }
            match tokio::time::timeout(Duration::from_secs(1), api.version()).await {
                Ok(Ok(found)) => {
                    version = Some(found);
                    break;
                }
                _ => tokio::time::sleep(Duration::from_millis(300)).await,
            }
        }
        let Some(version) = version else {
            let recent: Vec<String> = self
                .logs
                .recent(6)
                .iter()
                .map(|entry| entry.message.clone())
                .collect();
            let message = format!(
                "核心控制端口 {} 未就绪（60s 超时）：可能被其他代理软件占用或核心启动失败。\
                 请检查核心启动日志、配置读取和端口占用。最近日志：{}",
                request.controller_port,
                if recent.is_empty() {
                    "（无）".to_string()
                } else {
                    recent.join(" | ")
                }
            );
            inner.status.state = "error".to_string();
            inner.status.last_error = Some(message.clone());
            self.emit_status(&inner.status);
            let _ = self.cleanup_locked(&mut inner).await;
            self.cleanup_start_artifacts(
                request.mode,
                &request.config_path,
                &request.workdir,
                &asset_paths,
            );
            return Err(CommandError::new("engine", message));
        };
        self.logs.info(
            "core",
            format!(
                "核心控制 API 就绪：{version}（端口 {}）",
                request.controller_port
            ),
        );

        // 混合端口必须真正监听，否则流量无法走代理（常见于端口被 Clash Verge 等占用）
        if !wait_port_open(request.mixed_port, Duration::from_secs(5)).await {
            let message = format!(
                "混合代理端口 {} 未监听：请检查核心是否读取了正确配置、是否退出以及端口是否被占用",
                request.mixed_port
            );
            self.logs.error("core", message.clone());
            inner.status.state = "error".to_string();
            inner.status.last_error = Some(message.clone());
            inner.status.running = false;
            self.emit_status(&inner.status);
            let _ = self.cleanup_locked(&mut inner).await;
            self.cleanup_start_artifacts(
                request.mode,
                &request.config_path,
                &request.workdir,
                &asset_paths,
            );
            return Err(CommandError::new("engine", message));
        }

        inner.verify_ports = true;
        // helper 仅在收到当前会话的就绪确认后清理，禁止定时删除新会话文件。
        if request.mode == EngineMode::Tun {
            let wait_ready = || {
                wait_tun_ready_or_fail_fast(
                    &api,
                    &core_log_path,
                    core_log_offset,
                    TUN_READY_TIMEOUT,
                    cancelled,
                )
            };
            let mut ready = wait_ready().await;
            // 防火墙挡住核心时，界面会显示已连接，其他软件却全部超时。
            if cfg!(windows) && ready.is_ok() && silent(TUN_PROBE).await {
                self.logs.warn(
                    "core",
                    "防火墙挡住了 TUN 的 TCP 连接，已改用不受影响的 gVisor 协议栈 / A firewall blocks TCP on the TUN, switched to the gVisor stack",
                );
                ready = match api.use_gvisor_stack().await {
                    Ok(()) => wait_ready().await,
                    Err(err) => Err(err.to_string()),
                };
            }
            if let Err(reason) = ready {
                if cancelled() {
                    let _ = self.cleanup_locked(&mut inner).await;
                    return Err(CommandError::cancelled());
                }
                let mut error = CommandError::new(
                    "tun_not_ready",
                    format!(
                        "TUN 未就绪（{reason}），请在运行日志中检查核心和路由冲突 / TUN not ready ({reason})"
                    ),
                );
                self.logs.error("core", error.message.clone());
                if let Some(cleanup_error) = self.cleanup_locked(&mut inner).await {
                    error = error.with_detail(cleanup_error);
                }
                self.cleanup_start_artifacts(
                    request.mode,
                    &request.config_path,
                    &request.workdir,
                    &asset_paths,
                );
                inner.status.state = "error".to_string();
                inner.status.last_error = Some(error.to_string());
                self.emit_status(&inner.status);
                return Err(error);
            }
            let session = helper_session.as_ref();
            let identity = session.and_then(|status| status.pid.zip(status.config_generation));
            let result = match identity {
                Some((pid, generation)) => helper::request(
                    request.helper_port,
                    &request.helper_token,
                    HelperCommand::ConfirmCoreReady { pid, generation },
                )
                .await
                .map(|_| ()),
                None => Err(CommandError::new(
                    "helper",
                    "helper 未返回核心会话标识，请更新特权服务",
                )),
            };
            if let Err(err) = result {
                let _ = self.cleanup_locked(&mut inner).await;
                self.cleanup_start_artifacts(
                    request.mode,
                    &request.config_path,
                    &request.workdir,
                    &asset_paths,
                );
                inner.status.state = "error".to_string();
                inner.status.last_error = Some(err.to_string());
                self.emit_status(&inner.status);
                return Err(err);
            }
            inner.status.tun_enabled = true;
        }

        // 安全清理：核心已完成配置解析，销毁含敏感字段的配置与私钥资产
        self.cleanup_start_artifacts(
            request.mode,
            &request.config_path,
            &request.workdir,
            &asset_paths,
        );
        self.logs
            .info("engine", "敏感配置已从磁盘清理（仅保留在内存中）");

        // 首次连接要下载规则集，核心在此期间会断开所有连接；等它开始转发再报告已连接。
        let waiting = Instant::now();
        match api
            .wait_forwarding(request.mixed_port, FORWARDING_TIMEOUT, cancelled)
            .await
        {
            Forwarding::Ready => {
                let waited = waiting.elapsed();
                if waited > Duration::from_secs(1) {
                    self.logs.info(
                        "core",
                        format!("规则集载入用时 {:.1} 秒", waited.as_secs_f32()),
                    );
                }
            }
            Forwarding::Late => {
                self.logs.warn("core", RULES_LATE);
                inner.status.warnings.push(RULES_LATE.to_string());
            }
            Forwarding::Cancelled => {
                let _ = self.cleanup_locked(&mut inner).await;
                return Err(CommandError::cancelled());
            }
        }

        let app = self.app.clone();
        let api_for_stream = api.clone();
        inner.traffic_task = Some(tokio::spawn(async move {
            let (sender, mut receiver) = tokio::sync::mpsc::channel::<(u64, u64)>(32);
            let stream_api = api_for_stream.clone();
            tokio::spawn(async move {
                stream_api.stream_traffic(sender).await;
            });
            let mut up_total = 0u64;
            let mut down_total = 0u64;
            while let Some((up, down)) = receiver.recv().await {
                up_total = up_total.saturating_add(up);
                down_total = down_total.saturating_add(down);
                events::emit(
                    &app,
                    events::TRAFFIC,
                    traffic_point(up, down, up_total, down_total),
                );
            }
        }));

        inner.api = Some(api);
        inner.expected_import = request
            .imported_profile
            .as_ref()
            .and_then(|profile| ExpectedImport::new(Arc::clone(profile), &request.generated.plan))
            .map(Arc::new);
        inner.status.state = "running".to_string();
        inner.status.mode = Some(request.mode.as_str().to_string());
        inner.status.running = true;
        inner.status.started_at =
            Some(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
        self.emit_status(&inner.status);
        self.logs.info("engine", "引擎已启动");
        Ok(inner.status.clone())
    }

    /// 连接流程开始，先于核心启动通知界面和托盘。
    pub async fn begin_connecting(&self) {
        let mut inner = self.inner.lock().await;
        if inner.status.begin_connecting() {
            self.emit_status(&inner.status);
        }
    }

    /// 连接流程没有走到启动核心就失败或取消。
    pub async fn stop_connecting(&self) {
        let mut inner = self.inner.lock().await;
        if inner.status.stop_connecting() {
            self.emit_status(&inner.status);
        }
    }

    /// 停止引擎。
    pub async fn stop(&self) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        if let Some(error) = self.cleanup_locked(&mut inner).await {
            inner.status.state = "error".to_string();
            inner.status.last_error = Some(error);
            self.emit_status(&inner.status);
            return inner.status.clone();
        }
        inner.status.state = "idle".to_string();
        inner.status.running = false;
        inner.status.mode = None;
        inner.status.tun_enabled = false;
        inner.status.helper_mode = false;
        inner.status.pid = None;
        inner.status.started_at = None;
        inner.status.last_error = None;
        self.emit_status(&inner.status);
        self.logs.info("engine", "引擎已停止");
        inner.status.clone()
    }

    async fn cleanup_locked(&self, inner: &mut Inner) -> Option<String> {
        if let Some(task) = inner.traffic_task.take() {
            task.abort();
        }
        if let Some(task) = inner.log_task.take() {
            task.abort();
        }
        if let Some(task) = inner.stderr_task.take() {
            task.abort();
        }
        if let Some(task) = inner.conn_task.take() {
            task.abort();
        }
        let mut error = None;
        let pid = inner.status.pid.unwrap_or_default();
        let ports = [
            Listener::local(inner.status.mixed_port),
            Listener::local(inner.status.controller_port),
        ];
        let verify = inner.verify_ports;
        if inner.status.helper_mode && !inner.helper_token.is_empty() && inner.helper_port != 0 {
            let port = inner.helper_port;
            let token = inner.helper_token.clone();
            match helper::stop_owned_core(port, &token, true).await {
                Ok(stopped) => {
                    if verify && stopped {
                        child::verify("mihomo", pid, &ports).await;
                    }
                    inner.helper_token.clear();
                    inner.helper_port = 0;
                }
                Err(err) => {
                    let message = format!("mihomo PID={pid} ports={ports:?} 通过 helper 停止核心未确认，请安全断开重试 / Helper stop unconfirmed; retry safe disconnect: {err}");
                    self.logs.error("engine", message.clone());
                    error = Some(message);
                }
            }
        }
        inner.attached = false;
        if let Some(child) = inner.child.as_mut() {
            if let Err(err) =
                child::terminate(child, "mihomo", pid, if verify { &ports } else { &[] }).await
            {
                error = Some(err.to_string());
            } else {
                inner.child = None;
            }
        }
        inner.api = None;
        inner.expected_import = None;
        if error.is_none() {
            inner.verify_ports = false;
            if let Some(pid_file) = inner.pid_file.take() {
                child::remove(&pid_file);
            }
        }
        error
    }

    /// 切换代理组。
    pub async fn select_proxy(&self, group: &str, name: &str) -> CmdResult<()> {
        let api = self
            .api()
            .await
            .ok_or_else(|| CommandError::new("engine", "引擎未运行，无法切换代理组"))?;
        api.select_proxy(group, name).await?;
        events::emit(&self.app, events::PROXY_SELECTED, ());
        Ok(())
    }

    /// 读取代理组。
    pub async fn proxy_groups(&self) -> CmdResult<Vec<ProxyGroupInfo>> {
        let api = self
            .api()
            .await
            .ok_or_else(|| CommandError::new("engine", "引擎未运行"))?;
        api.proxy_groups().await
    }

    /// 延迟测试。
    pub async fn delay_test(&self, name: &str) -> CmdResult<u32> {
        let api = self
            .api()
            .await
            .ok_or_else(|| CommandError::new("engine", "引擎未运行"))?;
        api.delay(name, "http://www.gstatic.com/generate_204", 5000)
            .await
    }

    /// 当前 API 客户端。
    pub async fn api(&self) -> Option<MihomoApi> {
        self.inner.lock().await.api.clone()
    }

    /// 核心正在转发时的控制接口与混合端口。
    pub async fn forwarding(&self) -> Option<(MihomoApi, u16)> {
        let inner = self.inner.lock().await;
        if !inner.status.running || inner.status.state != "running" {
            return None;
        }
        Some((inner.api.clone()?, inner.status.mixed_port))
    }

    /// 核验当前已保存档案是否与本次核心会话一致。
    pub async fn imported_rules_status(&self, saved: Option<Arc<Profile>>) -> ImportStatus {
        let (api, expected) = {
            let inner = self.inner.lock().await;
            if saved.is_none() && inner.expected_import.is_none() {
                return ImportStatus::new(ImportState::None);
            }
            if !inner.status.running || inner.status.state != "running" {
                return ImportStatus::new(ImportState::Offline);
            }
            match (&inner.api, &inner.expected_import, &saved) {
                (Some(api), Some(expected), Some(saved)) if expected.same_profile(saved) => {
                    (api.clone(), expected.clone())
                }
                _ => return ImportStatus::new(ImportState::Pending),
            }
        };
        tokio::time::timeout(Duration::from_secs(4), api.verify_import(&expected))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(|| ImportStatus::new(ImportState::Unavailable))
    }

    /// 是否运行中（缓存状态，不探测真实进程）。
    pub async fn is_running(&self) -> bool {
        self.inner.lock().await.status.running
    }

    /// 同步编排警告，避免错误只出现在一闪而过的提示里。
    pub async fn set_warnings(&self, warnings: Vec<String>) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        inner.status.warnings = warnings;
        self.emit_status(&inner.status);
        inner.status.clone()
    }

    /// 核心是否真的存活：请求 mihomo REST API（2 秒超时）。
    ///
    /// `is_running()` 只是 App 缓存的状态；helper 被重启或 mihomo 意外退出时缓存仍可能是
    /// `true`。自动恢复监控用本方法判断「状态说在跑、实际已死」。
    pub async fn core_alive(&self) -> bool {
        let Some(api) = self.api().await else {
            return false;
        };
        tokio::time::timeout(Duration::from_secs(2), api.version())
            .await
            .map(|result| result.is_ok())
            .unwrap_or(false)
    }

    /// 区分明确停用和读取失败，避免一次控制请求异常触发恢复。
    pub async fn tun_active(&self) -> Option<bool> {
        let api = self.api().await?;
        tokio::time::timeout(Duration::from_secs(2), api.tun_active())
            .await
            .ok()?
            .ok()
    }

    /// 按是否跳过 VPN 设置校内分流组（不重启内核）。
    pub async fn apply_campus_target(&self, skip_vpn: bool) -> CmdResult<()> {
        if !self.is_running().await {
            return Ok(());
        }
        let target = if skip_vpn {
            names::DIRECT
        } else {
            names::PROXY_FDU
        };
        // 校外切换失败不能悄悄改用直连；调用方应报告本次失败。
        self.select_proxy(names::GROUP_CAMPUS, target).await
    }

    fn prepare_direct_workdir(
        &self,
        workdir: &Path,
        config_path: &Path,
        yaml: &str,
        assets: &[(String, String)],
    ) -> CmdResult<()> {
        std::fs::create_dir_all(workdir.join("rules"))?;
        for (file, content) in labvpn_core::rules::providers::builtin_rule_files() {
            std::fs::write(workdir.join("rules").join(file), content)?;
        }
        // 内置 geodata：避免 mihomo 首次启动联网下载数十 MB 导致就绪超时
        if let Ok(resource_dir) = self.app.path().resource_dir() {
            for name in ["GeoSite.dat", "geoip.metadb"] {
                let source = resource_dir.join("bin").join(name);
                let target = workdir.join(name);
                if source.is_file() && !target.exists() {
                    let _ = std::fs::copy(&source, &target);
                }
            }
        }
        for (rel, content) in assets {
            let rel_path = Path::new(rel);
            if rel_path.is_absolute() || rel.split(['/', '\\']).any(|segment| segment == "..") {
                return Err(CommandError::new(
                    "engine",
                    format!("非法附加资源路径: {rel}"),
                ));
            }
            let target = workdir.join(rel_path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            write_private_file(&target, content.as_bytes(), true)?;
        }
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_private_file(config_path, yaml.as_bytes(), true)?;
        Ok(())
    }

    fn cleanup_start_artifacts(
        &self,
        mode: EngineMode,
        config_path: &Path,
        workdir: &Path,
        asset_paths: &[String],
    ) {
        if mode == EngineMode::SystemProxy {
            secure_remove(config_path);
        }
        for relative in asset_paths {
            if relative.starts_with("keys/") {
                secure_remove(&workdir.join(relative));
            }
        }
    }

    fn emit_status(&self, status: &EngineStatus) {
        events::emit(&self.app, events::ENGINE_STATUS, status.clone());
    }
}

/// 等待规则集下载的上限。镜像太慢时照常进入已连接，由提示说明原因。
const FORWARDING_TIMEOUT: Duration = Duration::from_secs(20);
const RULES_LATE: &str = "规则或订阅还在下载，网页可能要等一会儿才能打开 / Still downloading rules or your subscription, pages may take a moment to load";

/// TUN 就绪上限：Windows 首次创建网卡要装驱动，Wintun 自身最长等 15 秒。
const TUN_READY_TIMEOUT: Duration = Duration::from_secs(20);

/// 只经过 TUN 的地址（Fake-IP 网段末尾）。核心在本机完成握手，不依赖外网。
const TUN_PROBE: (Ipv4Addr, u16) = (Ipv4Addr::new(198, 18, 255, 254), 80);

/// 连接是否石沉大海。连上或被拒绝都说明数据包走通了，只有防火墙丢包才会一直没有回应。
/// Windows 被拒绝后要重试约 2 秒才报错，时限要比它长。
async fn silent(target: (Ipv4Addr, u16)) -> bool {
    let connect = tokio::net::TcpStream::connect(target);
    tokio::time::timeout(Duration::from_secs(3), connect)
        .await
        .is_err()
}

/// 轮询 TUN 是否生效；若 core.log 已报 TUN 监听或路由冲突错误，立即快速失败而非干等超时。
async fn wait_tun_ready_or_fail_fast(
    api: &MihomoApi,
    log_path: &Path,
    log_offset: u64,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() {
            return Err("cancelled".into());
        }
        if matches!(
            tokio::time::timeout(Duration::from_secs(1), api.tun_active()).await,
            Ok(Ok(true))
        ) {
            return Ok(());
        }
        if let Some(reason) = detect_tun_init_error(log_path, log_offset) {
            return Err(reason);
        }
        if Instant::now() >= deadline {
            return Err("timeout waiting for tun.enable".to_string());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn detect_tun_init_error(log_path: &Path, offset: u64) -> Option<String> {
    use std::io::{Read, Seek};

    let mut file = std::fs::File::open(log_path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = if len < offset { 0 } else { offset };
    file.seek(std::io::SeekFrom::Start(start)).ok()?;
    let mut chunk = String::new();
    file.read_to_string(&mut chunk).ok()?;
    chunk
        .lines()
        .find(|line| {
            line.contains("Start TUN listening error") || line.contains("configure tun interface")
        })
        .map(|line| conn_log::redact_urls(line).into_owned())
}

#[tokio::test]
async fn an_answer_or_a_refusal_is_not_silence() {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let target = (Ipv4Addr::LOCALHOST, listener.local_addr().unwrap().port());
    assert!(!silent(target).await);
    drop(listener);
    assert!(!silent(target).await);
}

#[test]
fn tun_error_retains_system_reason_and_hides_url_path() {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let old = "Start TUN listening error: old\n";
    let recent = "Start TUN listening error: permission denied https://u:p@host.test/secret";
    std::fs::write(&path, format!("{old}{recent}")).unwrap();
    let error = detect_tun_init_error(&path, old.len() as u64).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(
        error,
        "Start TUN listening error: permission denied https://host.test/***"
    );
}

/// 把 mihomo 单行日志按「连接分类 / 普通核心日志」写入日志页。
fn push_mihomo_line(logs: &LogStore, line: &str) {
    let safe = conn_log::redact_urls(line);
    let line = safe.as_ref();
    if let Some(category) = conn_log::classify(line) {
        logs.info(category.source(), line);
    } else if line.contains("level=warning") {
        logs.warn("core", line);
    } else if line.contains("level=error") {
        logs.error("core", line);
    } else {
        logs.info("core", line);
    }
}

/// 尾部跟随 helper 的 `core.log`，只转发本次启动后新增的日志行。
///
/// TUN 模式下 mihomo 由 root helper 托管，stdout 不在 App 手里；连接日志只能从文件读取。
fn spawn_connection_tail(
    logs: Arc<LogStore>,
    path: PathBuf,
    mut offset: u64,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, AsyncSeekExt, BufReader};

        let mut buffer = String::new();
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let Ok(metadata) = tokio::fs::metadata(&path).await else {
                continue;
            };
            let len = metadata.len();
            if len < offset {
                // 文件被截断/轮转
                offset = 0;
            }
            if len == offset {
                continue;
            }
            let Ok(file) = tokio::fs::File::open(&path).await else {
                continue;
            };
            let mut reader = BufReader::new(file);
            if reader.seek(std::io::SeekFrom::Start(offset)).await.is_err() {
                continue;
            }
            loop {
                buffer.clear();
                match reader.read_line(&mut buffer).await {
                    Ok(0) => break,
                    Ok(read) => {
                        // 等待完整行，避免 URL 刚好被一次文件读取截断。
                        if !buffer.ends_with('\n') {
                            break;
                        }
                        offset += read as u64;
                        push_mihomo_line(&logs, buffer.trim_end());
                    }
                    Err(_) => break,
                }
            }
        }
    })
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
pub(crate) const O_NOFOLLOW_FLAG: i32 = 0x0100;
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
pub(crate) const O_NOFOLLOW_FLAG: i32 = 0o100000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
pub(crate) const O_NOFOLLOW_FLAG: i32 = 0o400000;
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "linux"
    ))
))]
pub(crate) const O_NOFOLLOW_FLAG: i32 = 0;

/// 使用受限权限写入文件（Unix 下创建即 0600 且不跟随符号链接）。
pub(crate) fn write_private_file(
    path: &Path,
    content: &[u8],
    private: bool,
) -> std::io::Result<()> {
    use std::io::Write;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing to follow symlink",
            ));
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(if private { 0o600 } else { 0o644 })
            .custom_flags(O_NOFOLLOW_FLAG);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if private { 0o600 } else { 0o644 };
        let _ = file.set_permissions(std::fs::Permissions::from_mode(mode));
    }
    file.write_all(content)?;
    file.sync_all()?;
    Ok(())
}

/// 覆盖并删除敏感文件（覆盖全部长度，上限 16 MiB），降低磁盘残留风险；遇符号链接只删链接本身。
pub(crate) fn secure_remove(path: &Path) {
    use std::io::Write;
    const MAX_ZERO_BYTES: u64 = 16 * 1024 * 1024;
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if metadata.is_file() && metadata.len() > 0 {
            let mut remaining = metadata.len().min(MAX_ZERO_BYTES);
            let mut options = std::fs::OpenOptions::new();
            options.write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(O_NOFOLLOW_FLAG);
            }
            if let Ok(mut file) = options.open(path) {
                let zeros = [0u8; 64 * 1024];
                while remaining > 0 {
                    let chunk = remaining.min(zeros.len() as u64) as usize;
                    if file.write_all(&zeros[..chunk]).is_err() {
                        break;
                    }
                    remaining -= chunk as u64;
                }
                let _ = file.sync_all();
            }
        }
    }
    let _ = std::fs::remove_file(path);
}

/// 清理上次异常退出遗留的核心进程（读取工作目录下的 PID 文件）与含密码的配置。
pub async fn cleanup_stale_core(workdir: &Path, binary: Option<&Path>) -> CmdResult<()> {
    child::recover(workdir, "mihomo.pid", binary, false).await?;
    let config = workdir.join("config.yaml");
    if config.exists() {
        secure_remove(&config);
        child::remove(&config);
    }
    let keys_dir = workdir.join("keys");
    if keys_dir.is_symlink() {
        return Err(CommandError::new(
            "io",
            "拒绝跟随密钥目录链接 / Unsafe key directory",
        ));
    }
    if keys_dir.try_exists()? {
        for entry in std::fs::read_dir(&keys_dir)? {
            let path = entry?.path();
            secure_remove(&path);
            child::remove(&path);
        }
    }
    Ok(())
}

/// 等待本地端口可连接。
async fn wait_port_open(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    false
}
