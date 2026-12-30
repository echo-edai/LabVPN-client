//! 特权 helper 客户端与安装/提权逻辑。

use std::path::{Path, PathBuf};
use std::time::Duration;

use labvpn_core::ipc::{Command, Request, Response, DEFAULT_PORT};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};

use crate::error::{CmdResult, CommandError};
use crate::platform;
use crate::services::core_bin;
use crate::state::AppState;

/// 单次 IPC 超时（启动核心可能较慢，单独放宽）。
const IPC_TIMEOUT: Duration = Duration::from_secs(90);
/// ping 超时
const PING_TIMEOUT: Duration = Duration::from_secs(2);
/// 授权后等待 helper 就绪；杀毒软件首次扫描可能拖慢启动。
const READY_TIMEOUT: Duration = Duration::from_secs(if ON_DEMAND { 30 } else { 10 });

/// Windows 不安装系统服务，需要 TUN 时才弹出授权启动 helper。
pub const ON_DEMAND: bool = cfg!(windows);

/// 启动 helper 的固定参数，路径由主程序解析，不接受界面传入。
#[derive(Clone)]
pub struct HelperSpec {
    helper: PathBuf,
    core: PathBuf,
    token_file: PathBuf,
    workdir: PathBuf,
    port: u16,
}

impl HelperSpec {
    fn resolve(state: &AppState) -> CmdResult<Self> {
        let helper = core_bin::resolve_helper(&state.app, &state.paths).ok_or_else(|| {
            CommandError::new("helper", "找不到 labvpn-helper，请先运行 sidecars 脚本")
        })?;
        let core = core_bin::resolve_core(&state.app, &state.paths)
            .path
            .ok_or_else(|| CommandError::new("helper", "找不到 mihomo 核心"))?;
        Ok(Self {
            helper,
            core,
            token_file: state.paths.token_file.clone(),
            workdir: state.paths.helper_workdir.clone(),
            port: default_port(),
        })
    }

    fn args(&self, command: &str) -> Vec<String> {
        vec![
            command.to_string(),
            "--port".to_string(),
            self.port.to_string(),
            "--token-file".to_string(),
            self.token_file.display().to_string(),
            "--workdir".to_string(),
            self.workdir.display().to_string(),
            "--core".to_string(),
            self.core.display().to_string(),
        ]
    }
}

/// 读取令牌文件（拒绝符号链接）。
pub fn read_token(token_file: &Path) -> CmdResult<String> {
    let metadata = std::fs::symlink_metadata(token_file)
        .map_err(|err| CommandError::new("helper", format!("读取 helper 令牌失败: {err}")))?;
    if metadata.file_type().is_symlink() {
        return Err(CommandError::new("helper", "拒绝读取符号链接 helper 令牌"));
    }
    let token = std::fs::read_to_string(token_file)
        .map_err(|err| CommandError::new("helper", format!("读取 helper 令牌失败: {err}")))?
        .trim()
        .to_string();
    if token.len() < 16 {
        return Err(CommandError::new("helper", "helper 令牌无效"));
    }
    Ok(token)
}

/// 确保令牌文件存在（0600，原子写入并拒绝跟随符号链接），返回令牌。
pub fn ensure_token(token_file: &Path) -> CmdResult<String> {
    if let Ok(metadata) = std::fs::symlink_metadata(token_file) {
        if metadata.file_type().is_symlink() {
            return Err(CommandError::new("helper", "helper 令牌路径不能为符号链接"));
        }
        if let Ok(token) = read_token(token_file) {
            return Ok(token);
        }
    }
    if let Some(parent) = token_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let token = crate::services::secrets::random_hex(32);
    let tmp = token_file.with_extension("tmp");
    crate::services::engine::write_private_file(&tmp, token.as_bytes(), true)?;
    std::fs::rename(&tmp, token_file)?;
    Ok(token)
}

/// 发送一条 IPC 请求。
pub async fn request(port: u16, token: &str, command: Command) -> CmdResult<Response> {
    request_with_timeout(port, token, command, IPC_TIMEOUT).await
}

/// 带超时的 IPC 请求。
pub async fn request_with_timeout(
    port: u16,
    token: &str,
    command: Command,
    timeout: Duration,
) -> CmdResult<Response> {
    // 同一时限覆盖连接、发送大配置和等待回复。
    tokio::time::timeout(timeout, exchange(port, token, command))
        .await
        .map_err(|_| {
            CommandError::new("helper", "等待 helper 响应超时 / Helper request timed out")
        })?
}

async fn exchange(port: u16, token: &str, command: Command) -> CmdResult<Response> {
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|err| {
            CommandError::new(
                "helper",
                format!("无法连接 helper（127.0.0.1:{port}）: {err}"),
            )
        })?;
    let (read_half, write_half) = stream.into_split();
    let envelope = Request {
        token: token.to_string(),
        command,
    };
    let mut writer = BufWriter::new(write_half);
    let payload = serde_json::to_string(&envelope)?;
    writer.write_all(payload.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await?;

    use tokio::io::AsyncReadExt;
    let mut reader = BufReader::new(read_half.take(1024 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    if line.trim().is_empty() {
        return Err(CommandError::new("helper", "helper 返回空响应"));
    }
    // Response 有兼容旧版的默认值，不能把任意 {"ok":true} 当成认证成功。
    let value: serde_json::Value = serde_json::from_str(line.trim())?;
    if !["helperVersion", "protocolVersion", "helperPid", "platform"]
        .iter()
        .all(|field| value.get(field).is_some())
    {
        return Err(CommandError::new(
            "helper",
            "无法识别特权服务响应 / Unrecognized helper response",
        ));
    }
    let response: Response = serde_json::from_value(value)?;
    if response.helper_pid == 0
        || response.helper_version.is_empty()
        || response.protocol_version == 0
        || response.platform != std::env::consts::OS
    {
        return Err(CommandError::new(
            "helper",
            "特权服务标识无效 / Invalid helper identity",
        ));
    }
    if !response.ok {
        return Err(CommandError::new(
            "helper",
            response
                .error
                .as_ref()
                .map(super::vpn::safe_error)
                .unwrap_or_else(|| "helper 返回失败".to_string()),
        ));
    }
    Ok(response)
}

/// 探测 helper 是否运行；返回响应（含版本/状态）。
pub async fn ping(port: u16, token: &str) -> Option<Response> {
    request_with_timeout(port, token, Command::Ping, PING_TIMEOUT)
        .await
        .ok()
}

fn matches_app_version(response: &Response) -> bool {
    response.helper_version == env!("CARGO_PKG_VERSION")
        && labvpn_core::ipc::is_compatible(response.protocol_version)
}

/// 等到 helper 以主程序的版本及协议应答；旧服务在替换期间仍可能响应。
///
/// `exited` 返回进程提前退出的原因，此时不必等到超时。
async fn wait_ready(
    port: u16,
    token: &str,
    exited: impl Fn() -> Option<String> + Sync,
) -> CmdResult<()> {
    let mut previous = None;
    let outcome = tokio::time::timeout(READY_TIMEOUT, async {
        loop {
            if let Some(response) = ping(port, token).await {
                if matches_app_version(&response) {
                    break None;
                }
                previous = Some(response);
            }
            if let Some(reason) = exited() {
                break Some(reason);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await;
    let version = env!("CARGO_PKG_VERSION");
    let message = match (outcome, previous) {
        (Ok(None), _) => return Ok(()),
        (Ok(Some(reason)), _) => format!("特权服务启动失败 / Helper failed to start: {reason}"),
        (Err(_), Some(response)) => {
            let protocol = labvpn_core::ipc::PROTOCOL_VERSION;
            return Err(CommandError::new(
                "helper_version",
                format!(
                    "特权服务更新未确认：需要 {version}（协议 {protocol}），收到 {}（协议 {}）/ Helper version or protocol mismatch",
                    response.helper_version, response.protocol_version,
                ),
            ));
        }
        (Err(_), None) => {
            format!("未收到特权服务 {version} 的响应 / No response from the updated helper")
        }
    };
    Err(CommandError::new("helper", message))
}

/// 已启动进程的退出码，仍在运行时为 `None`。
#[cfg(any(windows, test))]
type ExitCheck = Box<dyn Fn() -> Option<u32> + Send + Sync>;

/// 按需启动：同版本已在运行就直接使用，旧版本先退出，再由 `launch` 请求授权。
#[cfg(any(windows, test))]
async fn start_on_demand(
    cancel: &crate::state::ConnectionEpoch,
    epoch: u64,
    spec: &HelperSpec,
    token: &str,
    launch: impl FnOnce() -> CmdResult<ExitCheck> + Send + 'static,
) -> CmdResult<()> {
    match cancel.until(epoch, authenticated(spec.port, token)).await? {
        Some(response) if matches_app_version(&response) => return Ok(()),
        Some(_) => cancel.until(epoch, stop(spec.port, token)).await??,
        None => {}
    }
    let log = spec.workdir.join("helper.log");
    let offset = std::fs::metadata(&log).map_or(0, |meta| meta.len());
    if cancel.current() != epoch {
        return Err(CommandError::cancelled());
    }
    // UAC 不可中途丢弃，提权返回时必须拿到子进程句柄。
    let exit_code = tokio::task::spawn_blocking(launch)
        .await
        .map_err(|err| CommandError::new("helper", format!("启动任务失败: {err}")))??;
    cancel
        .until(
            epoch,
            wait_ready(spec.port, token, || {
                exit_code().map(|code| exit_reason(&log, offset, code))
            }),
        )
        .await?
}

/// 提权进程的窗口是隐藏的，失败原因只能从它本次写入的日志里取。
#[cfg(any(windows, test))]
fn exit_reason(log: &Path, offset: u64, code: u32) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut recent = Vec::new();
    if let Ok(mut file) = std::fs::File::open(log) {
        if file.seek(SeekFrom::Start(offset)).is_ok() {
            let _ = file.read_to_end(&mut recent);
        }
    }
    String::from_utf8_lossy(&recent)
        .lines()
        .rev()
        .find_map(|line| line.split_once("[ERROR] "))
        .map(|(_, reason)| reason.to_string())
        .unwrap_or_else(|| format!("进程已退出，退出码 {code}"))
}

/// 端口上是谁在回应。
enum Owner {
    Ours(Response),
    /// 没有监听，或者回应的不是本程序的 helper。
    Other,
    /// 有监听但一直没有回应，可能是正忙的 helper。
    Silent,
}

/// 旧版 helper 的 Ping 要等启停和路由检查，不能因为一次超时就当成别人的服务，否则核心会留在后台。
async fn identify(port: u16, token: &str) -> Owner {
    // Windows 连接空闲端口约两秒才返回拒绝，先用绑定确认是否有监听。
    if platform::probe_local_listener(port).is_ok() {
        return Owner::Other;
    }
    for wait in [400, 1000, 2000] {
        let ping = exchange(port, token, Command::Ping);
        match tokio::time::timeout(Duration::from_millis(wait), ping).await {
            Ok(Ok(response)) => return Owner::Ours(response),
            Ok(Err(_)) => return Owner::Other,
            Err(_) => {}
        }
    }
    Owner::Silent
}

async fn authenticated(port: u16, token: &str) -> Option<Response> {
    match identify(port, token).await {
        Owner::Ours(response) => Some(response),
        Owner::Other | Owner::Silent => None,
    }
}

fn cleanup_token(state: &AppState) -> Option<String> {
    let path = &state.paths.token_file;
    if !path.exists() {
        return None;
    }
    read_token(path)
        .map_err(|err| state.logs.warn("cleanup", err.to_string()))
        .ok()
}

pub(super) async fn stop_previous_core(state: &AppState) -> CmdResult<()> {
    let Some(token) = cleanup_token(state) else {
        return Ok(());
    };
    stop_owned_core(default_port(), &token, false)
        .await
        .map(drop)
}

/// 仅在确认核心已停止时返回 true，未认证的监听器无需再等端口释放。
///
/// `started` 表示核心是本次连接通过这个 helper 启动的，此时没有回应也必须要求它停止。
pub(super) async fn stop_owned_core(port: u16, token: &str, started: bool) -> CmdResult<bool> {
    match identify(port, token).await {
        Owner::Ours(_) => {}
        Owner::Silent if started => {
            super::logs::cleanup_warning(format!(
                "端口 {port} 的 helper 暂时没有回应，继续要求停止核心"
            ));
            return stop_core(port, token).await.map(|()| true);
        }
        Owner::Other | Owner::Silent => {
            super::logs::cleanup_warning(format!("端口 {port} 未收到认证成功的 helper 响应，跳过"));
            return Ok(false);
        }
    }
    if let Err(err) = stop_core(port, token).await {
        if authenticated(port, token)
            .await
            .is_some_and(|r| r.status.is_none_or(|s| s.running))
        {
            return Err(err);
        }
        super::logs::cleanup_warning(format!("helper 未确认仍有核心运行：{err}"));
        return Ok(false);
    }
    Ok(true)
}

/// 已认证的按需 helper 退出后，即使端口立即被其他程序使用也不再干预。
async fn stop(port: u16, token: &str) -> CmdResult<()> {
    let acknowledged = shutdown(port, token).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while authenticated(port, token).await.is_some() {
        if !acknowledged || tokio::time::Instant::now() >= deadline {
            return Err(CommandError::new(
                "helper",
                "正在运行的特权服务未能停止 / The running helper did not stop",
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !acknowledged {
        super::logs::cleanup_warning(format!("helper 未确认退出，端口 {port} 已无认证响应"));
    }
    Ok(())
}

#[cfg(windows)]
static ELEVATED: std::sync::Mutex<Option<std::sync::Arc<crate::platform::ElevatedProcess>>> =
    std::sync::Mutex::new(None);

/// 仅关闭按需启动的 helper。认证失败绝不按名称或端口结束进程。
pub(super) async fn close_temporary(state: &AppState) -> CmdResult<()> {
    if is_installed() {
        return Ok(());
    }
    let port = default_port();
    #[cfg(windows)]
    let process = ELEVATED
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone();
    let token = cleanup_token(state);
    #[cfg(windows)]
    let mut stopped_pid = None;
    if let Some(token) = token.as_deref() {
        if let Some(response) = authenticated(port, token).await {
            state.logs.info("cleanup", "请求临时 helper 退出");
            let pid = response.helper_pid;
            stop(port, token).await.map_err(|err| {
                super::child::cleanup_error(format!("labvpn-helper PID={pid} port={port}: {err}"))
            })?;
            #[cfg(windows)]
            {
                stopped_pid = Some(pid);
            }
        } else {
            state.logs.warn(
                "cleanup",
                format!("端口 {port} 未收到认证成功的 helper 响应，跳过"),
            );
        }
    }
    #[cfg(windows)]
    {
        if let Some(process) = process {
            let pid = process.pid();
            tokio::time::timeout(Duration::from_secs(5), async {
                while process.is_running() {
                    // 取消可能早于 UAC 返回后的首次监听。
                    if stopped_pid != Some(pid) {
                        if let Some(token) = token.as_deref() {
                            if authenticated(port, token)
                                .await
                                .is_some_and(|r| r.helper_pid == pid)
                                && shutdown(port, token).await
                            {
                                stopped_pid = Some(pid);
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .map_err(|_| {
                super::child::cleanup_error(format!("labvpn-helper PID={pid} port={port}"))
            })?;
            ELEVATED
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .take();
        }
    }
    Ok(())
}

/// 停止必须确认核心已退出，避免把 IPC 成功误当作清理成功。
pub async fn stop_core(port: u16, token: &str) -> CmdResult<()> {
    let response =
        request_with_timeout(port, token, Command::StopCore, Duration::from_secs(10)).await?;
    if !response.status.is_some_and(|status| !status.running) {
        return Err(CommandError::new(
            "helper",
            "核心退出未确认 / Core exit was not confirmed",
        ));
    }
    Ok(())
}

/// 停止 helper。
pub async fn shutdown(port: u16, token: &str) -> bool {
    request_with_timeout(port, token, Command::Shutdown, Duration::from_secs(10))
        .await
        .is_ok()
}

/// macOS/Linux 服务定义文件路径。
#[allow(dead_code)] // Windows 不安装系统服务，该函数仅非 Windows 使用
pub fn service_definition_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/Library/LaunchDaemons/app.labvpn.helper.plist")
    }
    #[cfg(target_os = "linux")]
    {
        PathBuf::from("/etc/systemd/system/labvpn-helper.service")
    }
    #[cfg(windows)]
    {
        // Windows 不安装服务，用占位路径表示"无需安装"
        PathBuf::new()
    }
}

/// helper 是否已安装为系统服务。
pub fn is_installed() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        service_definition_path().exists()
    }
}

/// 让当前版本的 helper 就绪：安装并启动系统服务（弹出系统授权）。
#[cfg(not(windows))]
pub async fn install(state: &AppState) -> CmdResult<()> {
    launch_elevated(state, "install").await
}

/// 让当前版本的 helper 就绪：未运行时弹出 UAC 启动，主程序退出后它随之退出。
#[cfg(windows)]
pub async fn install(state: &AppState) -> CmdResult<()> {
    install_for_connection(state, state.disconnect_epoch.current()).await
}

#[cfg(windows)]
pub(super) async fn install_for_connection(state: &AppState, epoch: u64) -> CmdResult<()> {
    use tauri::Manager;
    let spec = HelperSpec::resolve(state)?;
    let token = ensure_token(&spec.token_file)?;
    let owner = state
        .app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map(|handle| handle.0 as isize);
    let launch = elevated_launch(owner, &spec);
    let logs = std::sync::Arc::clone(&state.logs);
    start_on_demand(&state.disconnect_epoch, epoch, &spec, &token, move || {
        logs.info("helper", "TUN 需要管理员权限，正在请求授权");
        launch()
    })
    .await
}

/// 弹出 UAC 启动 helper，并让它跟随当前进程退出。
#[cfg(windows)]
fn elevated_launch(
    owner: Option<isize>,
    spec: &HelperSpec,
) -> impl FnOnce() -> CmdResult<ExitCheck> + Send + 'static {
    let helper = spec.helper.clone();
    let mut args = spec.args("serve");
    args.extend(["--parent-pid".to_string(), std::process::id().to_string()]);
    move || {
        let process = platform::run_as_admin(owner, &helper, &args)
            .map_err(|err| CommandError::new("helper", err))?
            .ok_or_else(|| {
                CommandError::new(
                    "helper_declined",
                    "未获得管理员授权：需要 TUN 请重试并在授权窗口选择“是”，不需要可在设置中关闭 / Administrator approval was declined: retry and choose Yes, or turn TUN off in Settings",
                )
            })?;
        let process = std::sync::Arc::new(process);
        *ELEVATED.lock().unwrap_or_else(|err| err.into_inner()) = Some(process.clone());
        Ok(Box::new(move || process.exit_code()) as ExitCheck)
    }
}

/// 卸载系统服务（弹出系统授权）。
#[cfg(not(windows))]
pub async fn uninstall(state: &AppState) -> CmdResult<()> {
    let helper = core_bin::resolve_helper(&state.app, &state.paths)
        .ok_or_else(|| CommandError::new("helper", "找不到 labvpn-helper"))?;
    run_elevated(vec![helper.display().to_string(), "uninstall".to_string()]).await
}

/// 停止按需启动的 helper。
#[cfg(windows)]
pub async fn uninstall(state: &AppState) -> CmdResult<()> {
    close_temporary(state).await
}

/// 不安装服务，临时以管理员身份运行。
#[cfg(not(windows))]
pub async fn start_elevated(state: &AppState) -> CmdResult<()> {
    launch_elevated(state, "serve").await
}

/// Windows 本来就是按需启动。
#[cfg(windows)]
pub async fn start_elevated(state: &AppState) -> CmdResult<()> {
    install(state).await
}

#[cfg(not(windows))]
async fn launch_elevated(state: &AppState, command: &str) -> CmdResult<()> {
    let spec = HelperSpec::resolve(state)?;
    let token = ensure_token(&spec.token_file)?;
    let mut args = vec![spec.helper.display().to_string()];
    args.extend(spec.args(command));
    run_elevated(args).await?;
    wait_ready(spec.port, &token, || None).await
}

#[cfg(not(windows))]
async fn run_elevated(args: Vec<String>) -> CmdResult<()> {
    tokio::task::spawn_blocking(move || elevate(&args))
        .await
        .map_err(|err| CommandError::new("helper", format!("提权任务失败: {err}")))?
}

/// 以管理员权限执行命令（macOS: osascript；Linux: pkexec）。
#[cfg(not(windows))]
fn elevate(args: &[String]) -> CmdResult<()> {
    if args.is_empty() {
        return Err(CommandError::new("helper", "空命令"));
    }
    #[cfg(target_os = "macos")]
    {
        let script = shell_join(args);
        let escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
        let apple_script = format!(
            "do shell script \"{escaped}\" with prompt \"LabVPN 需要管理员权限来启用 TUN 模式\" with administrator privileges"
        );
        let output = platform::hidden_command("osascript")
            .args(["-e", &apple_script])
            .output()
            .map_err(|err| CommandError::new("helper", format!("调用 osascript 失败: {err}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.contains("User canceled") || stderr.contains("-128") {
                return Err(CommandError::new("helper", "用户取消了管理员授权"));
            }
            return Err(CommandError::new(
                "helper",
                format!("提权执行失败: {stderr}"),
            ));
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let pkexec_available = crate::services::core_bin::command_exists("pkexec");
        let output = if pkexec_available {
            let mut command_args = vec!["--disable-internal-agent".to_string()];
            command_args.extend(args.iter().cloned());
            platform::hidden_command("pkexec")
                .args(&command_args)
                .output()
        } else {
            let mut command_args = args.to_vec();
            command_args.insert(0, "-n".to_string());
            platform::hidden_command("sudo")
                .args(&command_args)
                .output()
        }
        .map_err(|err| CommandError::new("helper", format!("提权执行失败: {err}")))?;
        if !output.status.success() {
            return Err(CommandError::new(
                "helper",
                format!(
                    "提权执行失败（请确保 pkexec 或 sudo 可用）：{}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            ));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = args;
        Err(CommandError::new("helper", "当前平台不支持提权"))
    }
}

/// 用单引号转义并拼接命令（用于 osascript，仅 macOS 使用）。
#[cfg(target_os = "macos")]
fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./:=@".contains(c))
            {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\"'\"'"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 默认 IPC 端口。
pub fn default_port() -> u16 {
    DEFAULT_PORT
}

#[cfg(test)]
mod tests {
    use super::*;
    use labvpn_core::ipc::CoreStatus;

    #[test]
    fn verifies_both_helper_version_and_protocol_after_update() {
        let expected = Response::success();
        assert!(matches_app_version(&expected));
        assert!(!matches_app_version(&Response {
            helper_version: "0.1.19".into(),
            ..expected.clone()
        }));
        assert!(!matches_app_version(&Response {
            protocol_version: 0,
            ..expected
        }));
    }

    /// 占用一个空闲端口，返回后立即释放。
    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    fn spec(name: &str) -> HelperSpec {
        let workdir = std::env::temp_dir().join(format!("labvpn {name} {}", std::process::id()));
        std::fs::create_dir_all(&workdir).unwrap();
        HelperSpec {
            helper: "labvpn-helper".into(),
            core: "mihomo".into(),
            token_file: workdir.join("helper.token"),
            workdir,
            port: free_port(),
        }
    }

    /// macOS 上，其他测试启动的子进程可能短暂继承刚关闭的监听，等它释放。
    fn listen(port: u16) -> std::net::TcpListener {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            match std::net::TcpListener::bind(("127.0.0.1", port)) {
                Ok(listener) => return listener,
                Err(err) if std::time::Instant::now() >= deadline => panic!("端口 {port}：{err}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    /// 按给定版本应答的 helper，收到停止命令后释放端口。
    fn serve_version(port: u16, version: &str) {
        use std::io::{BufRead, Write};
        let listener = listen(port);
        let version = version.to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                std::io::BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                let Ok(request) = serde_json::from_str::<Request>(&line) else {
                    continue;
                };
                let response = Response {
                    helper_version: version.clone(),
                    ..Response::success()
                };
                let payload = serde_json::to_string(&response).unwrap() + "\n";
                stream.write_all(payload.as_bytes()).unwrap();
                if request.command == Command::Shutdown {
                    break;
                }
            }
        });
    }

    #[tokio::test]
    async fn unrelated_listener_never_receives_stop() {
        for response in [
            "HTTP/1.0 200 OK".into(),
            r#"{"ok":true}"#.into(),
            serde_json::to_string(&Response::failure("denied")).unwrap(),
        ] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream)
                    .read_line(&mut line)
                    .await
                    .unwrap();
                assert_eq!(
                    serde_json::from_str::<Request>(&line).unwrap().command,
                    Command::Ping
                );
                stream
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .unwrap();
            };
            let (result, ()) = tokio::join!(stop_owned_core(port, "test-token", true), server);
            result.unwrap();
            assert!(
                tokio::time::timeout(Duration::from_millis(20), listener.accept())
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn busy_helper_is_still_asked_to_stop_our_core() {
        use labvpn_core::ipc::CoreStatus;
        // silent = 前几次 Ping 不回应的次数。旧版 helper 忙的时候就是这样。
        for (silent, started, expected) in [(1, false, true), (3, true, true), (3, false, false)] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let mut held = Vec::new();
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    if held.len() < silent {
                        held.push(stream);
                        continue;
                    }
                    let mut line = String::new();
                    if BufReader::new(&mut stream)
                        .read_line(&mut line)
                        .await
                        .unwrap()
                        == 0
                    {
                        continue;
                    }
                    let response = Response::success().with_status(CoreStatus::default());
                    let payload = serde_json::to_string(&response).unwrap() + "\n";
                    stream.write_all(payload.as_bytes()).await.unwrap();
                }
            });
            let stopped = stop_owned_core(port, "test-token", started).await.unwrap();
            assert_eq!(stopped, expected, "silent={silent} started={started}");
            server.abort();
        }
    }

    #[tokio::test]
    async fn cleanup_requires_a_confirmed_running_core() {
        use labvpn_core::ipc::CoreStatus;
        for running in [false, true] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = async {
                for command in [Command::Ping, Command::StopCore, Command::Ping] {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut line = String::new();
                    BufReader::new(&mut stream)
                        .read_line(&mut line)
                        .await
                        .unwrap();
                    let request: Request = serde_json::from_str(&line).unwrap();
                    assert_eq!(request.command, command);
                    assert_eq!(request.token, "test-token");
                    let response = if command == Command::StopCore {
                        Response::failure("test failure")
                    } else {
                        Response::success().with_status(CoreStatus {
                            running,
                            ..Default::default()
                        })
                    };
                    let payload = serde_json::to_string(&response).unwrap() + "\n";
                    stream.write_all(payload.as_bytes()).await.unwrap();
                }
            };
            let (result, ()) = tokio::join!(stop_owned_core(port, "test-token", true), server);
            assert_eq!(result.is_err(), running);
        }
    }

    #[tokio::test]
    async fn cancelled_helper_readiness_does_not_wait_for_timeout() {
        let spec = spec("cancel");
        let cancel = crate::state::ConnectionEpoch::default();
        let (started, ready) = tokio::sync::oneshot::channel();
        let attempt = start_on_demand(&cancel, 0, &spec, "test-token", move || {
            started.send(()).unwrap();
            Ok(Box::new(|| None))
        });
        let interrupt = async {
            ready.await.unwrap();
            cancel.advance();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(attempt, interrupt)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().code, "lifecycle");
        std::fs::remove_dir_all(&spec.workdir).unwrap();
    }

    #[tokio::test]
    async fn running_helper_of_the_same_version_is_reused() {
        let spec = spec("reuse");
        serve_version(spec.port, env!("CARGO_PKG_VERSION"));
        let launch = || panic!("已经就绪时不应再请求授权");
        start_on_demand(&Default::default(), 0, &spec, "test-token", launch)
            .await
            .unwrap();
        std::fs::remove_dir_all(&spec.workdir).unwrap();
    }

    #[tokio::test]
    async fn outdated_helper_leaves_before_the_new_one_starts() {
        let spec = spec("replace");
        let port = spec.port;
        serve_version(port, "0.1.0");
        let launch = move || {
            // 旧进程没有退出时，端口一直被占用，这里会失败。
            serve_version(port, env!("CARGO_PKG_VERSION"));
            Ok(Box::new(|| None) as ExitCheck)
        };
        start_on_demand(&Default::default(), 0, &spec, "test-token", launch)
            .await
            .unwrap();
        std::fs::remove_dir_all(&spec.workdir).unwrap();
    }

    #[tokio::test]
    async fn early_exit_reports_the_reason_from_this_launch() {
        let spec = spec("exit");
        let log = spec.workdir.join("helper.log");
        std::fs::write(&log, "[t] [ERROR] 上一次的错误\n").unwrap();
        let launch = move || {
            let mut text = std::fs::read_to_string(&log).unwrap();
            text.push_str("[t] [INFO] 启动\n[t] [ERROR] 监听失败：端口被占用\n");
            std::fs::write(&log, text).unwrap();
            Ok(Box::new(|| Some(1u32)) as ExitCheck)
        };
        let started = std::time::Instant::now();
        let message = start_on_demand(&Default::default(), 0, &spec, "test-token", launch)
            .await
            .unwrap_err()
            .to_string();
        assert!(message.contains("监听失败：端口被占用"), "{message}");
        assert!(!message.contains("上一次"), "{message}");
        assert!(started.elapsed() < Duration::from_secs(5));

        let message = start_on_demand(&Default::default(), 0, &spec, "test-token", || {
            Ok(Box::new(|| Some(7u32)) as ExitCheck)
        })
        .await
        .unwrap_err()
        .to_string();
        assert!(message.contains('7'), "没有日志时给出退出码：{message}");
        std::fs::remove_dir_all(&spec.workdir).unwrap();
    }

    #[tokio::test]
    async fn declined_elevation_is_returned_as_is() {
        let spec = spec("declined");
        let launch = || Err(CommandError::new("helper_declined", "未获得管理员授权"));
        let error = start_on_demand(&Default::default(), 0, &spec, "test-token", launch)
            .await
            .unwrap_err();
        assert_eq!(error.code, "helper_declined");
        std::fs::remove_dir_all(&spec.workdir).unwrap();
    }

    /// 真实 helper 提权启动；本机运行会弹出授权窗口。
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "需要管理员授权，并用 LABVPN_HELPER_BIN 指定 labvpn-helper.exe"]
    async fn real_helper_starts_elevated_from_a_path_with_spaces() {
        let token = "0123456789abcdef";
        let mut spec = spec("安装 目录");
        spec.helper = spec.workdir.join("labvpn-helper.exe");
        spec.core = spec.helper.clone();
        std::fs::copy(std::env::var("LABVPN_HELPER_BIN").unwrap(), &spec.helper).unwrap();
        std::fs::write(&spec.token_file, token).unwrap();

        let cancel = Default::default();
        let start = || start_on_demand(&cancel, 0, &spec, token, elevated_launch(None, &spec));
        start().await.unwrap();
        let reuse = || panic!("已经就绪时不应再请求授权");
        start_on_demand(&Default::default(), 0, &spec, token, reuse)
            .await
            .unwrap();
        stop(spec.port, token).await.unwrap();

        let _occupied = std::net::TcpListener::bind(("127.0.0.1", spec.port)).unwrap();
        let message = start().await.unwrap_err().to_string();
        assert!(message.contains("监听失败"), "{message}");
    }

    // 独立回环端口模拟协议，不访问本机特权服务。
    async fn stop_result(response: Response) -> CmdResult<()> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut stream, line) = tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap() != 0 {
                        break (stream, line);
                    }
                }
            })
            .await
            .unwrap();
            let request: Request = serde_json::from_str(&line).unwrap();
            assert_eq!(request.command, Command::StopCore);
            assert_eq!(request.token, "test-token");
            let payload = serde_json::to_string(&response).unwrap() + "\n";
            stream.write_all(payload.as_bytes()).await.unwrap();
        });
        let result = stop_core(port, "test-token").await;
        task.await.unwrap();
        result
    }

    #[tokio::test]
    async fn stop_requires_explicit_exited_status() {
        assert!(stop_result(Response::success()).await.is_err());
        assert!(stop_result(Response::success().with_status(CoreStatus {
            running: true,
            ..CoreStatus::default()
        }))
        .await
        .is_err());
        assert!(stop_result(Response::failure("denied")).await.is_err());
        assert!(
            stop_result(Response::success().with_status(CoreStatus::default()))
                .await
                .is_ok()
        );
    }
}
