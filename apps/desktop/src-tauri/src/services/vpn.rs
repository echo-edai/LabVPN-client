//! 校内 VPN（fdu-connect）进程管理。
//!
//! 设计：
//! - 管理模式下由 LabVPN 启动/停止 fdu-connect（SOCKS5 出口）；
//! - 复用模式只核验用户指定的本地 SOCKS5 端口；
//! - 密码只写入权限 0600 的临时 config.toml，不进入命令行参数（避免 ps 泄漏）；
//! - 通过日志识别登录成功/失败，失败时回传最近日志便于排障。

use std::hash::{Hash, Hasher};
use std::net::{SocketAddr, SocketAddrV4, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use labvpn_core::campus::CampusRoutes;
use labvpn_core::config::{
    defaults, AppConfig, CampusPortForward, CampusVpnConfig, CampusVpnProtocol, PortForwardProtocol,
};
use tauri::Manager;

use crate::state::AppState;
use labvpn_core::vpn_log::EVENT_PREFIX;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, watch, Mutex, Notify};

use super::child::{self, Listener};
use crate::dto::{ExistingVpn, VpnErrorKind, VpnStatus, VpnTestResult};
use crate::error::{CmdResult, CommandError};
use crate::events;
use crate::paths::AppPaths;
use crate::services::logs::LogStore;
use crate::services::secrets::SecretStore;
use crate::services::vpn_auth::{AuthUi, Challenge, AUTH_TIMEOUT, BRIDGE_VERSION};
use crate::services::vpn_ending::{self, Ending, NextStep, SignInHold};

/// 创建 fdu-connect 子进程命令；Windows 下隐藏控制台窗口（避免黑框/抢焦点）。
fn fdu_command(binary: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(binary);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// fdu-connect 的 stdout 里混有错误行（如 `[SOCKS5] ... [E]: server: context deadline exceeded`），
/// 统一按 info 记录会让「运行日志 → 校内 VPN」难以定位；这里把错误关键字提升为 warn。
fn vpn_log_level(line: &str) -> &'static str {
    const ERROR_MARKERS: &[&str] = &[
        "[e]:",
        "error:",
        " fatal",
        "fatalf",
        "panic",
        "登录失败",
        "认证失败",
        "cannot login",
        "permission denied",
        "parse config",
        "unknown configuration key",
        "x509:",
        "errsessioninvalid",
        "erracldenied",
        "session expired",
        "session maintenance failed",
        "登录会话已过期",
        "complete trusted device challenge",
    ];
    const WARN_MARKERS: &[&str] = &[
        "failed",
        "timeout",
        "deadline exceeded",
        "reset by peer",
        "broken pipe",
        "connection refused",
        "no route to host",
        "retrying",
        "acl: refusing",
    ];
    let lower = line.to_ascii_lowercase();
    if ERROR_MARKERS.iter().any(|marker| lower.contains(marker)) {
        "error"
    } else if WARN_MARKERS.iter().any(|marker| lower.contains(marker)) {
        "warn"
    } else {
        "info"
    }
}

/// 会话级健康计数（供结构化事件与 60s 巡检使用，不滞留明文凭据）。
#[derive(Default)]
struct VpnHealth {
    keepalive_ok: u64,
    keepalive_fail: u64,
    fail_streak: u64,
    tunnel_down_since: Option<Instant>,
    session_started: Option<Instant>,
    socks_retry: u64,
    tunnel_reset: u64,
}

impl VpnHealth {
    fn reset_session(&mut self) {
        *self = Self {
            session_started: Some(Instant::now()),
            ..Self::default()
        };
    }

    fn snapshot_line(&self) -> String {
        let state = if self.fail_streak >= 3 {
            "down"
        } else if self.fail_streak > 0 {
            "degraded"
        } else {
            "ok"
        };
        let down = self
            .tunnel_down_since
            .map(|since| format!(" 中断持续={}s", since.elapsed().as_secs()))
            .unwrap_or_default();
        format!(
            "{EVENT_PREFIX} 健康巡检 keepalive_ok={} keepalive_fail={} 连续失败={} 状态={state}{down}",
            self.keepalive_ok, self.keepalive_fail, self.fail_streak
        )
    }

    fn end_line(&self, reason: &str) -> String {
        let uptime = self
            .session_started
            .map(|start| start.elapsed().as_secs())
            .unwrap_or(0);
        format!(
            "{EVENT_PREFIX} 会话结束（{reason}）时长={uptime}s keepalive_ok={} keepalive_fail={} 数据重连={} SOCKS重试={}",
            self.keepalive_ok, self.keepalive_fail, self.tunnel_reset, self.socks_retry
        )
    }
}

/// 去掉 fdu-connect 行内时间前缀（`2026/10/27 10:16:43 `）。
fn strip_inner_ts(message: &str) -> &str {
    let mut parts = message.splitn(3, ' ');
    let (Some(first), Some(second)) = (parts.next(), parts.next()) else {
        return message;
    };
    if first.len() >= 8 && first.contains('/') && second.matches(':').count() == 2 {
        return parts.next().unwrap_or("");
    }
    message
}

/// 识别连接层关键事件并转成可检索的 `[VPN事件]` 日志。
fn classify_vpn_line(line: &str, health: &mut VpnHealth) -> Option<(&'static str, String)> {
    let message = strip_inner_ts(line.trim());
    if message.starts_with("Start FDU Connect") {
        health.reset_session();
        return Some(("info", format!("{EVENT_PREFIX} 会话开始：{message}")));
    }
    if message.starts_with("TWFID:") {
        return None;
    }
    if message.starts_with("Update TWFID") {
        return Some(("info", format!("{EVENT_PREFIX} TWFID 授权 twfid=***")));
    }
    if message.starts_with("TWFID has been authorized") {
        return Some(("info", format!("{EVENT_PREFIX} 登录成功 twfid=***")));
    }
    if message.starts_with("Server session ID:") {
        return Some(("info", format!("{EVENT_PREFIX} 会话建立 session_id=***")));
    }
    if message.starts_with("KeepAlive: OK") {
        health.keepalive_ok += 1;
        health.fail_streak = 0;
        if let Some(since) = health.tunnel_down_since.take() {
            return Some((
                "info",
                format!(
                    "{EVENT_PREFIX} 隧道恢复 中断时长={}s keepalive_ok={} keepalive_fail={}",
                    since.elapsed().as_secs(),
                    health.keepalive_ok,
                    health.keepalive_fail
                ),
            ));
        }
        return None;
    }
    if message.starts_with("KeepAlive:") {
        health.keepalive_fail += 1;
        health.fail_streak += 1;
        if health.tunnel_down_since.is_none() {
            health.tunnel_down_since = Some(Instant::now());
        }
        return match health.fail_streak {
            3 => Some((
                "warn",
                format!(
                    "{EVENT_PREFIX} 隧道中断：KeepAlive 连续失败 3 次（{message}）；\
                     fdu-connect 不会自动重新登录，只能等待隧道恢复或重启校内 VPN"
                ),
            )),
            10 => Some((
                "warn",
                format!(
                    "{EVENT_PREFIX} 隧道持续中断：KeepAlive 连续失败 {} 次，建议重启校内 VPN",
                    health.fail_streak
                ),
            )),
            _ => None,
        };
    }
    if message.starts_with("MotionPro tunnel lost") {
        health.tunnel_reset += 1;
        health.tunnel_down_since.get_or_insert_with(Instant::now);
        return Some((
            "warn",
            format!("{EVENT_PREFIX} 隧道中断，正在用现有会话重新建立：{message}"),
        ));
    }
    if message.starts_with("MotionPro tunnel restored") {
        let down = health
            .tunnel_down_since
            .take()
            .map_or(0, |since| since.elapsed().as_secs());
        return Some(("info", format!("{EVENT_PREFIX} 隧道恢复 中断时长={down}s")));
    }
    if message.starts_with("Error occurred while receiving")
        || message.starts_with("Error occurred while sending")
    {
        health.tunnel_reset += 1;
        return Some((
            "warn",
            format!("{EVENT_PREFIX} RVPN 数据连接异常，fdu-connect 正在重新握手：{message}"),
        ));
    }
    if message.contains("still connecting after")
        || (message.contains("attempt") && message.contains("failed"))
    {
        health.socks_retry += 1;
    }
    None
}

/// 自动重启策略常量：KeepAlive 连续失败达到阈值即重启（等效重新授权）。
const AUTO_RESTART_FAIL_THRESHOLD: u64 = 3;
/// 自动重启频率保护窗口。
const AUTO_RESTART_WINDOW: Duration = Duration::from_secs(30 * 60);
/// 窗口内最多自动重启次数。
const AUTO_RESTART_MAX_PER_WINDOW: usize = 3;

/// TCP KeepAlive 探测状态（通过 fdu-connect SOCKS5 做真实 TCP 探测）。
#[derive(Default)]
struct TcpHealth {
    /// 探测成功次数
    ok: u64,
    /// 探测失败次数
    fail: u64,
    /// 连续失败次数
    fail_streak: u64,
    /// 上次探测时间
    last_probe: Option<Instant>,
    /// 连续失败开始时间
    down_since: Option<Instant>,
    /// 最近一次错误
    last_error: Option<String>,
}

/// TCP KeepAlive 探测间隔。
const TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(60);
/// 单次探测总超时（fdu-connect 内部 SOCKS 宽限最长 20s，外加余量）。
const TCP_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(25);

/// 构造 DNS A 查询（TCP DNS 探测用，纯函数便于单测）。
fn build_dns_query(host: &str) -> Vec<u8> {
    let mut query = Vec::with_capacity(64);
    query.extend_from_slice(&[0x4c, 0x56]); // ID
    query.extend_from_slice(&[0x01, 0x00]); // 标准查询，递归期望
    query.extend_from_slice(&[0x00, 0x01]); // QDCOUNT = 1
    query.extend_from_slice(&[0x00, 0x00]); // ANCOUNT
    query.extend_from_slice(&[0x00, 0x00]); // NSCOUNT
    query.extend_from_slice(&[0x00, 0x00]); // ARCOUNT
    for label in host.split('.') {
        let bytes = label.as_bytes();
        query.push(bytes.len() as u8);
        query.extend_from_slice(bytes);
    }
    query.push(0);
    query.extend_from_slice(&[0x00, 0x01]); // QTYPE A
    query.extend_from_slice(&[0x00, 0x01]); // QCLASS IN
    query
}

/// 只验证本地端口能进行无认证 SOCKS5 握手；不请求目标地址。
async fn connect_socks5(port: u16, timeout: Duration) -> Result<TcpStream, String> {
    // 通配地址监听时，系统仍可能允许绑定回环地址。先尝试真实连接。
    let mut stream = match tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::ConnectionRefused => {
            return Err("没有程序在监听 / No listener on this port".into())
        }
        Ok(Err(err)) if err.kind() != std::io::ErrorKind::TimedOut => {
            return Err(format!("TCP 连接失败 / TCP connect failed: {err}"))
        }
        _ if crate::platform::probe_local_listener(port).is_ok() => {
            return Err("没有程序在监听 / No listener on this port".into())
        }
        _ => return Err("TCP 连接超时 / TCP connect timed out".into()),
    };
    tokio::time::timeout(timeout, async {
        stream
            .write_all(&[5, 1, 0])
            .await
            .map_err(|err| format!("SOCKS5 握手写失败 / Greeting write failed: {err}"))?;
        let mut method = [0; 2];
        stream
            .read_exact(&mut method)
            .await
            .map_err(|err| format!("SOCKS5 握手读失败 / Greeting read failed: {err}"))?;
        if method != [5, 0] {
            return Err("未确认无认证 SOCKS5 / No-auth SOCKS5 handshake was not accepted".into());
        }
        Ok(stream)
    })
    .await
    .unwrap_or_else(|_| Err("SOCKS5 握手超时 / SOCKS5 handshake timed out".into()))
}

async fn check_socks5(port: u16) -> Result<(), String> {
    connect_socks5(port, Duration::from_secs(1)).await.map(drop)
}

/// 通过 fdu-connect 的 SOCKS5 端口做 TCP KeepAlive 探测。
///
/// - `port == 53`：发送 TCP DNS 查询并等待应答（推荐，能真实验证隧道数据面）；
/// - 其它端口：完成 SOCKS5 CONNECT 后等待 2 秒，若对端未立即关闭则视为可用（近似判断）。
async fn probe_tcp_via_socks(socks_port: u16, host: &str, port: u16) -> Result<u64, String> {
    let started = Instant::now();
    let mut stream = connect_socks5(socks_port, Duration::from_secs(3)).await?;

    // CONNECT 请求
    let mut request = vec![0x05, 0x01, 0x00];
    if let Ok(ipv4) = host.parse::<std::net::Ipv4Addr>() {
        request.push(0x01);
        request.extend_from_slice(&ipv4.octets());
    } else if let Ok(ipv6) = host.parse::<std::net::Ipv6Addr>() {
        request.push(0x04);
        request.extend_from_slice(&ipv6.octets());
    } else {
        let domain = host.as_bytes();
        if domain.is_empty() || domain.len() > 255 {
            return Err("探测终点不是合法 IP/域名".to_string());
        }
        request.push(0x03);
        request.push(domain.len() as u8);
        request.extend_from_slice(domain);
    }
    request.extend_from_slice(&port.to_be_bytes());
    tokio::time::timeout(Duration::from_secs(3), stream.write_all(&request))
        .await
        .map_err(|_| "SOCKS5 CONNECT 写超时".to_string())?
        .map_err(|err| format!("SOCKS5 CONNECT 写失败：{err}"))?;

    // 读 CONNECT 应答（fdu-connect 可能宽限 2s 后先回成功）
    let mut head = [0u8; 4];
    tokio::time::timeout(TCP_KEEPALIVE_TIMEOUT, stream.read_exact(&mut head))
        .await
        .map_err(|_| "SOCKS5 CONNECT 应答超时（隧道数据面可能中断）".to_string())?
        .map_err(|err| format!("SOCKS5 CONNECT 应答失败：{err}"))?;
    if head[0] != 0x05 || head[1] != 0x00 {
        return Err(format!("SOCKS5 CONNECT 被拒绝（rep={}）", head[1]));
    }
    let skip = match head[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut len = [0u8; 1];
            tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut len))
                .await
                .map_err(|_| "SOCKS5 应答读超时".to_string())?
                .map_err(|err| format!("SOCKS5 应答读失败：{err}"))?;
            len[0] as usize
        }
        _ => return Err(format!("SOCKS5 应答地址类型未知（{}）", head[3])),
    };
    let mut tail = vec![0u8; skip + 2];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut tail))
        .await
        .map_err(|_| "SOCKS5 应答读超时".to_string())?
        .map_err(|err| format!("SOCKS5 应答读失败：{err}"))?;

    if port == 53 {
        // 真实数据往返：TCP DNS 查询
        let query = build_dns_query("www.baidu.com");
        let mut framed = Vec::with_capacity(query.len() + 2);
        framed.extend_from_slice(&(query.len() as u16).to_be_bytes());
        framed.extend_from_slice(&query);
        tokio::time::timeout(TCP_KEEPALIVE_TIMEOUT, stream.write_all(&framed))
            .await
            .map_err(|_| "TCP DNS 查询写超时（隧道数据面可能中断）".to_string())?
            .map_err(|err| format!("TCP DNS 查询写失败：{err}"))?;
        let mut len_buf = [0u8; 2];
        tokio::time::timeout(TCP_KEEPALIVE_TIMEOUT, stream.read_exact(&mut len_buf))
            .await
            .map_err(|_| "TCP DNS 应答超时（隧道数据面可能中断）".to_string())?
            .map_err(|err| format!("TCP DNS 应答读失败：{err}"))?;
        let length = u16::from_be_bytes(len_buf) as usize;
        if !(12..=4096).contains(&length) {
            return Err(format!("TCP DNS 应答长度异常（{length}）"));
        }
        let mut response = vec![0u8; length];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut response))
            .await
            .map_err(|_| "TCP DNS 应答内容超时".to_string())?
            .map_err(|err| format!("TCP DNS 应答内容读失败：{err}"))?;
        let rcode = response[3] & 0x0f;
        let answers = u16::from_be_bytes([response[6], response[7]]);
        if rcode != 0 {
            return Err(format!("TCP DNS 返回错误码 {rcode}"));
        }
        if answers == 0 {
            return Err("TCP DNS 无应答记录".to_string());
        }
    } else {
        // 非 DNS 目标必须收到数据，不能把 SOCKS 的提前成功当成远端可用
        let mut probe = [0u8; 1];
        match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut probe)).await {
            Ok(Ok(0)) => return Err("TCP 探测目标已关闭连接".to_string()),
            Ok(Err(err)) => return Err(format!("TCP 探测读失败：{err}")),
            Ok(Ok(_)) => {}
            Err(_) => {
                return Err("目标没有返回数据，不能确认隧道可用；建议使用 DNS 端口探测".into())
            }
        }
    }
    Ok(started.elapsed().as_millis() as u64)
}

/// 可用来验证隧道往返的校园 DNS 地址。
fn campus_dns_target(config: &CampusVpnConfig) -> Option<String> {
    config
        .active_probe_targets()
        .into_iter()
        .find(|target| target.port == 53 && target.host != config.keepalive_host)
        .map(|target| target.host)
}

/// 用配置中的校园 TCP DNS 验证真实数据往返，不发送凭据；没有适用目标时返回 `None`。
pub async fn probe_campus_dns(config: &CampusVpnConfig) -> Option<Result<u64, String>> {
    let host = campus_dns_target(config)?;
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        probe_tcp_via_socks(config.socks_port, &host, 53),
    )
    .await
    .unwrap_or_else(|_| Err("校园 DNS 探测总超时".into()));
    Some(result)
}

/// 自动重启的并发保护与频率记录。
#[derive(Default)]
struct RestartGuard {
    in_progress: bool,
    history: Vec<Instant>,
    cap_logged: bool,
}

/// 是否应该触发自动重启（纯函数，便于单测）。
fn should_auto_restart(
    fail_streak: u64,
    state: &str,
    history_len: usize,
    in_progress: bool,
) -> bool {
    fail_streak >= AUTO_RESTART_FAIL_THRESHOLD
        && state == "running"
        && !in_progress
        && history_len < AUTO_RESTART_MAX_PER_WINDOW
}

fn same_session_config(previous: &CampusVpnConfig, next: &CampusVpnConfig) -> bool {
    let mut session = previous.clone();
    session.auto_detect_campus = next.auto_detect_campus;
    session.skip_when_on_campus = next.skip_when_on_campus;
    // 保活目标由桌面端读取，不进入连接程序的配置。
    session.keepalive_host.clone_from(&next.keepalive_host);
    session.keepalive_port = next.keepalive_port;
    session.probe_targets.clone_from(&next.probe_targets);
    session.campus_cidrs.clone_from(&next.campus_cidrs);
    session == *next
}

#[derive(Debug, Clone, Copy)]
struct ManagedForward {
    protocol: PortForwardProtocol,
    bind: SocketAddr,
    remote: SocketAddrV4,
}

impl ManagedForward {
    fn new(config: &CampusPortForward, socks_port: u16) -> CmdResult<Self> {
        let bind = config
            .bind_endpoint()
            .filter(|address| address.port() != socks_port)
            .ok_or_else(|| {
                CommandError::new(
                    "vpnForward",
                    "转发需要独立的回环监听端口 / Forwarding requires a separate loopback port",
                )
            })?;
        let remote = config.remote_endpoint().ok_or_else(|| {
            CommandError::new(
                "vpnForward",
                "转发目标必须是 IPv4 地址和非零端口 / Forward requires an IPv4 destination and nonzero port",
            )
        })?;
        Ok(Self {
            protocol: config.protocol,
            bind,
            remote,
        })
    }

    fn probe_bind(self) -> std::io::Result<()> {
        match self.protocol {
            PortForwardProtocol::Tcp => crate::platform::probe_tcp_listener(self.bind),
            PortForwardProtocol::Udp => UdpSocket::bind(self.bind).map(drop),
        }
    }

    fn protocol_name(self) -> &'static str {
        match self.protocol {
            PortForwardProtocol::Tcp => "TCP",
            PortForwardProtocol::Udp => "UDP",
        }
    }

    fn listener_ready(self, lines: &[String]) -> bool {
        let marker = format!(
            "{} port forwarding: {} -> {}",
            self.protocol_name(),
            self.bind,
            self.remote
        );
        if !lines
            .iter()
            .any(|line| strip_inner_ts(line.trim()) == marker)
        {
            return false;
        }
        // TCP 在绑定成功后才打印；UDP 先打印，还需确认端口已绑定。
        self.protocol == PortForwardProtocol::Tcp
            || self
                .probe_bind()
                .is_err_and(|err| err.kind() == std::io::ErrorKind::AddrInUse)
    }
}

struct Inner {
    state: String,
    child: Option<ManagedProcess>,
    pid: Option<u32>,
    error_kind: Option<VpnErrorKind>,
    binary_path: Option<PathBuf>,
    existing: bool,
    last_error: Option<String>,
    message: Option<String>,
    config: Option<CampusVpnConfig>,
    health: Option<Arc<std::sync::Mutex<VpnHealth>>>,
    health_task: Option<tokio::task::JoinHandle<()>>,
    /// TCP KeepAlive 探测状态（fdu-connect 的 UDP KeepAlive 已禁用）
    tcp_health: Arc<std::sync::Mutex<TcpHealth>>,
    launch_generation: u64,
}

impl Inner {
    /// 只在子进程已确认退出、端口已释放后丢弃句柄。
    fn clear_child(&mut self) {
        if let Some(task) = self.health_task.take() {
            task.abort();
        }
        self.health = None;
        self.child = None;
        self.pid = None;
    }
}

/// 校内 VPN 管理器。
pub struct VpnManager {
    app: AppHandle,
    status_event: &'static str,
    logs: Arc<LogStore>,
    inner: Mutex<Inner>,
    restart_guard: Mutex<RestartGuard>,
    auth: AuthUi,
    /// 需要用户处理的登录，自动流程不再重试
    hold: SignInHold,
    cancel_seq: watch::Sender<u64>,
    /// 连接程序退出时唤醒监控
    exited: Arc<Notify>,
    /// 会话意外结束，校内分流还没有调整
    ended: AtomicBool,
}

/// 等锁期间也阻止随后才开始的登录，避免漏掉取消信号。
pub struct CancelLogin<'a>(&'a watch::Sender<u64>);
impl<'a> CancelLogin<'a> {
    fn begin(signal: &'a watch::Sender<u64>) -> Self {
        signal.send_modify(|pending| *pending += 1);
        Self(signal)
    }

    fn subscribe(signal: &watch::Sender<u64>) -> CmdResult<watch::Receiver<u64>> {
        let rx = signal.subscribe();
        if *rx.borrow() != 0 {
            return Err(CommandError::cancelled());
        }
        Ok(rx)
    }
}

impl Drop for CancelLogin<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

impl VpnManager {
    /// 创建管理器。
    pub fn new(app: AppHandle, logs: Arc<LogStore>, status_event: &'static str) -> Self {
        let (cancel_seq, _) = watch::channel(0u64);
        Self {
            app,
            logs,
            status_event,
            restart_guard: Mutex::new(RestartGuard::default()),
            auth: AuthUi::default(),
            hold: SignInHold::default(),
            cancel_seq,
            exited: Arc::default(),
            ended: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                state: "stopped".to_string(),
                child: None,
                pid: None,
                error_kind: None,
                binary_path: None,
                existing: false,
                last_error: None,
                message: None,
                config: None,
                health: None,
                health_task: None,
                tcp_health: Arc::new(std::sync::Mutex::new(TcpHealth::default())),
                launch_generation: 0,
            }),
        }
    }

    /// 立即中止任何进行中的交互登录与等待。
    pub fn cancel_inflight(&self) -> CancelLogin<'_> {
        let guard = CancelLogin::begin(&self.cancel_seq);
        self.auth.cancel_all(&self.app);
        guard
    }

    fn subscribe(&self) -> CmdResult<watch::Receiver<u64>> {
        CancelLogin::subscribe(&self.cancel_seq)
    }

    /// 路由和检测设置变化不要求重新登录，连接参数变化才需要。
    pub async fn configuration_changed(&self, config: &CampusVpnConfig) -> bool {
        self.inner
            .lock()
            .await
            .config
            .as_ref()
            .is_some_and(|previous| !same_session_config(previous, config))
    }

    /// 当前状态。
    pub async fn status(&self, config: &CampusVpnConfig) -> VpnStatus {
        let mut inner = self.inner.lock().await;
        self.notice_exit(config, &mut inner).await;
        self.snapshot(config, &inner)
    }

    /// 进程自行退出后更新状态，并保留网关给出的原因。
    async fn notice_exit(&self, config: &CampusVpnConfig, inner: &mut Inner) {
        let Some(child) = inner.child.as_mut() else {
            return;
        };
        let exit = if child.readers.is_finished() {
            // 输出已经结束，进程随即退出
            tokio::time::timeout(Duration::from_secs(1), child.process.wait())
                .await
                .ok()
        } else {
            child.process.try_wait().transpose()
        };
        let Some(Ok(status)) = exit else {
            return;
        };
        let code = status
            .code()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "signal".to_string());
        self.logs.warn(
            "vpn",
            format!("{EVENT_PREFIX} fdu-connect 进程退出 code={code}"),
        );
        child.drain().await;
        let reason = match child.ending() {
            Some(ending) => {
                self.remember(child.account, &ending);
                ending.message
            }
            None => format!("fdu-connect 进程退出（{status}）"),
        };
        let kind = if child.ending().is_some() {
            failure_kind("vpnAuth", &reason)
        } else {
            VpnErrorKind::Exited
        };
        if let Err(err) = self.kill_child(inner).await {
            self.logs.error("vpn", err.to_string());
        }
        inner.error_kind = Some(kind);
        inner.state = "error".to_string();
        inner.last_error = Some(reason);
        self.ended.store(true, Ordering::Release);
        self.emit(config, inner);
    }

    /// 自动重试有风险的登录，留到用户主动连接时再提交。
    fn remember(&self, account: u64, ending: &Ending) {
        if ending.next == NextStep::WaitForUser {
            self.hold.set(account, ending.message.clone());
        }
    }

    /// 测试登录会怎样影响正在使用的会话。
    ///
    /// MotionPro 账号通常只能在线一处；现有会话的隧道不通时，按需要重新登录处理。
    pub(super) async fn live_session(
        &self,
        config: &CampusVpnConfig,
        secrets: &SecretStore,
    ) -> LiveSession {
        let mut inner = self.inner.lock().await;
        self.notice_exit(config, &mut inner).await;
        let (Some(child), Some(live)) = (inner.child.as_ref(), inner.config.as_ref()) else {
            return LiveSession::Separate;
        };
        let password = secrets.get(&config.password_key()).unwrap_or_default();
        let next = (config, account_fingerprint(config, &password));
        let session = live_session((live, child.account), next);
        let usable = child
            .health
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .tunnel_down_since
            .is_none()
            && check_socks5(live.socks_port).await.is_ok();
        if session == LiveSession::SameSignIn && !usable {
            return LiveSession::SameAccount;
        }
        session
    }

    /// 用户主动连接，允许再次提交之前被拒绝的账号密码。
    pub fn allow_sign_in(&self) {
        self.hold.clear();
    }

    /// TCP KeepAlive 探测状态快照（ok, fail, fail_streak, down_since）。
    async fn tcp_health_snapshot(&self) -> (u64, u64, u64, Option<Instant>) {
        let inner = self.inner.lock().await;
        let health = match inner.tcp_health.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        (
            health.ok,
            health.fail,
            health.fail_streak,
            health.down_since,
        )
    }

    /// EasyConnect 做 TCP 探测，桥接协议只检查本机 SOCKS5 是否响应。
    ///
    /// 只在 VPN 处于 running 状态时探测；结果写入日志并驱动自动重启。
    pub async fn tcp_keepalive_tick(&self) {
        let (config, health, socks_port) = {
            let inner = self.inner.lock().await;
            let Some(config) = inner.config.as_ref() else {
                return;
            };
            if inner.state != "running" || inner.child.is_none() {
                return;
            }
            (
                config.clone(),
                Arc::clone(&inner.tcp_health),
                config.socks_port,
            )
        };
        {
            let mut guard = match health.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if let Some(last) = guard.last_probe {
                let interval = if config.protocol.is_bridged() {
                    Duration::from_secs(15)
                } else {
                    TCP_KEEPALIVE_INTERVAL
                };
                if last.elapsed() < interval {
                    return;
                }
            }
            guard.last_probe = Some(Instant::now());
        }
        let target = if config.protocol.is_bridged() {
            "本机 SOCKS5"
        } else {
            "校内隧道"
        };
        let result = if config.protocol.is_bridged() {
            // 学校网关可能拒绝公共 DNS，不能用它作为桥接连接重新登录的依据。
            let started = Instant::now();
            check_socks5(socks_port)
                .await
                .map(|()| started.elapsed().as_millis() as u64)
        } else {
            let primary = tokio::time::timeout(
                Duration::from_secs(20),
                probe_tcp_via_socks(socks_port, &config.keepalive_host, config.keepalive_port),
            )
            .await
            .unwrap_or_else(|_| Err("主探测总超时".into()));
            // 单个公共 DNS 被封锁不能作为拆除校园隧道的依据。
            if primary.is_err() {
                match probe_campus_dns(&config).await {
                    Some(Ok(ms)) => {
                        self.logs.warn(
                            "vpn",
                            format!("主探测 {target} 失败，但校园 DNS 数据往返正常，保留当前隧道"),
                        );
                        Ok(ms)
                    }
                    _ => primary,
                }
            } else {
                primary
            }
        };
        let mut guard = match health.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        match result {
            Ok(elapsed_ms) => {
                guard.ok += 1;
                guard.fail_streak = 0;
                guard.down_since = None;
                guard.last_error = None;
                drop(guard);
                self.logs.info(
                    "vpn",
                    format!("{EVENT_PREFIX} TCP KeepAlive 成功（{target}，{elapsed_ms}ms）"),
                );
            }
            Err(err) => {
                guard.fail += 1;
                guard.fail_streak += 1;
                if guard.down_since.is_none() {
                    guard.down_since = Some(Instant::now());
                }
                guard.last_error = Some(err.clone());
                let streak = guard.fail_streak;
                let fail = guard.fail;
                let ok = guard.ok;
                drop(guard);
                self.logs.warn(
                    "vpn",
                    format!(
                        "{EVENT_PREFIX} TCP KeepAlive 失败（{target}，连续 {streak} 次，ok={ok} fail={fail}）：{err}"
                    ),
                );
            }
        }
    }

    /// KeepAlive 连续失败时自动重启 fdu-connect（等效重新授权）。
    ///
    /// 返回是否真的执行了重启。带 30 分钟窗口内最多 3 次的频率保护，避免网络长时间
    /// 不可用时反复杀进程。
    pub async fn auto_restart_if_needed(
        &self,
        config: &CampusVpnConfig,
        secrets: &Arc<SecretStore>,
        paths: &AppPaths,
    ) -> bool {
        let (tcp_ok, tcp_fail, tcp_streak, down_since) = self.tcp_health_snapshot().await;
        let mut guard = self.restart_guard.lock().await;
        if tcp_streak == 0 {
            guard.cap_logged = false;
            return false;
        }
        let now = Instant::now();
        guard
            .history
            .retain(|when| now.duration_since(*when) < AUTO_RESTART_WINDOW);
        let running = {
            let inner = self.inner.lock().await;
            inner.state == "running" && inner.child.is_some()
        };
        if !should_auto_restart(
            tcp_streak,
            if running { "running" } else { "stopped" },
            guard.history.len(),
            guard.in_progress,
        ) {
            if tcp_streak >= AUTO_RESTART_FAIL_THRESHOLD
                && guard.history.len() >= AUTO_RESTART_MAX_PER_WINDOW
                && !guard.cap_logged
            {
                guard.cap_logged = true;
                let message = format!(
                    "{EVENT_PREFIX} TCP KeepAlive 连续失败 {} 次，但 30 分钟内已自动重启 {} 次，暂停自动重连；请手动重连或检查网络",
                    tcp_streak,
                    guard.history.len()
                );
                drop(guard);
                self.logs.error("vpn", message);
            }
            return false;
        }
        guard.in_progress = true;
        guard.history.push(now);
        drop(guard);

        self.logs.warn(
            "vpn",
            format!(
                "{EVENT_PREFIX} TCP KeepAlive 连续失败 {} 次（{}，ok={} fail={}，中断约 {} 秒），尝试恢复 fdu-connect",
                tcp_streak,
                config.protocol.label(),
                tcp_ok,
                tcp_fail,
                down_since.map(|since| since.elapsed().as_secs()).unwrap_or(0)
            ),
        );
        // 桥接协议再握手一次，若已自行恢复则沿用原进程。退出或被拒绝的账号不重试。
        if !config.protocol.is_bridged() {
            let _ = self.stop(config).await;
        }
        let result = self.start(config, secrets, paths, false).await;
        {
            let mut guard = self.restart_guard.lock().await;
            guard.in_progress = false;
        }
        match result {
            Ok(_) => {
                self.logs.info(
                    "vpn",
                    format!("{EVENT_PREFIX} 自动重启完成，等待 TCP KeepAlive 恢复"),
                );
                true
            }
            Err(err) => {
                self.logs.error(
                    "vpn",
                    format!("{EVENT_PREFIX} 自动重启失败：{}", safe_error(&err)),
                );
                false
            }
        }
    }

    /// 启动（或复用）校内 VPN。
    pub async fn start(
        &self,
        config: &CampusVpnConfig,
        secrets: &Arc<SecretStore>,
        paths: &AppPaths,
        interactive: bool,
    ) -> CmdResult<VpnStatus> {
        if !config.enabled {
            return Ok(self.status(config).await);
        }
        let mut cancel_rx = self.subscribe()?;
        let (forward, my_gen) = {
            let mut inner = self.inner.lock().await;
            // 先记下上一次会话的结束原因，再决定能否自动登录。
            self.notice_exit(config, &mut inner).await;
            if inner.child.is_some()
                && (!config.managed
                    || inner
                        .config
                        .as_ref()
                        .is_some_and(|old| !same_session_config(old, config)))
            {
                self.kill_child(&mut inner).await?;
            }
            inner.config = Some(config.clone());
            inner.last_error = None;
            inner.message = None;
            inner.existing = false;

            // 复用是显式选择，不用监听状态猜测进程身份。
            if !config.managed {
                inner.binary_path = resolve_binary(&self.app, config, paths);
                let result = tokio::select! {
                    _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
                    result = check_socks5(config.socks_port) => result,
                };
                if let Err(err) = result {
                    return Err(self.port_error(config, &mut inner, err));
                }
                inner.state = "reusing".to_string();
                inner.existing = true;
                self.logs.info(
                    "vpn",
                    format!(
                        "复用 127.0.0.1:{}，SOCKS5 握手通过 / Reusing configured SOCKS5 endpoint",
                        config.socks_port
                    ),
                );
                self.emit(config, &inner);
                return Ok(self.snapshot(config, &inner));
            }

            let forward = config
                .port_forwarding
                .as_ref()
                .map(|forward| ManagedForward::new(forward, config.socks_port))
                .transpose()
                .map_err(|err| self.startup_error(config, &mut inner, err))?;
            if let Some(child) = inner.child.as_mut() {
                match child.reusable(config.socks_port, &mut cancel_rx).await {
                    Ok(true) => {
                        inner.state = "running".into();
                        inner.message = Some(ready_message(config.socks_port));
                        self.emit(config, &inner);
                        return Ok(self.snapshot(config, &inner));
                    }
                    Ok(false) => {
                        self.logs.warn(
                            "vpn",
                            "原连接未响应，已回收，正在重新登录 / Replacing unresponsive connector",
                        );
                        inner.clear_child();
                    }
                    Err(err) => return Err(self.startup_error(config, &mut inner, err)),
                }
            }
            cleanup_stale_vpn(
                &paths.vpn_dir,
                resolve_binary(&self.app, config, paths).as_deref(),
            )
            .await?;
            if let Err(err) = super::ports::available(config.socks_port, false).await {
                return Err(self.port_error(
                    config,
                    &mut inner,
                    format!("托管端口无法绑定，请修复端口 / Cannot bind managed port, repair ports: {err}"),
                ));
            }
            if let Some(forward) = forward {
                let available = match forward.protocol {
                    PortForwardProtocol::Tcp => {
                        super::ports::available_at(forward.bind, false).await
                    }
                    PortForwardProtocol::Udp => forward.probe_bind(),
                };
                if let Err(err) = available {
                    let error = CommandError::new(
                        "vpnForward",
                        format!("校内端口转发监听不可用 / Campus forwarding listener unavailable: {} {} ({err})", forward.protocol_name(), forward.bind),
                    );
                    return Err(self.startup_error(config, &mut inner, error));
                }
            }

            inner.launch_generation = inner.launch_generation.wrapping_add(1);
            let my_gen = inner.launch_generation;
            inner.state = "starting".to_string();
            inner.message = Some("正在登录校园 VPN / Signing in to campus VPN".to_string());
            self.emit(config, &inner);
            (forward, my_gen)
        };

        // 释放 inner 锁后再等待 45s-300s 登录/认证，避免阻塞 status() 与 stop()。
        let request = LaunchRequest {
            config,
            secrets,
            paths,
            port: config.socks_port,
            forward,
            interactive,
            testing: false,
            persist_session: true,
        };
        let launched = self.launch(request, &mut cancel_rx).await;

        let mut inner = self.inner.lock().await;
        let canceled = inner.launch_generation != my_gen || cancel_rx.has_changed().unwrap_or(true);
        let mut process = match launched {
            Ok(process) => process,
            Err(error) => {
                if !canceled {
                    return Err(self.startup_error(config, &mut inner, error));
                }
                return Err(error);
            }
        };
        if canceled {
            process.stop().await?;
            return Err(CommandError::new(
                "vpnAuth",
                "已取消校内 VPN 登录 / Campus VPN sign-in canceled",
            ));
        }

        inner.pid = process.process.id();
        inner.binary_path = Some(process.binary.clone());
        inner.health = Some(Arc::clone(&process.health));
        let health = Arc::clone(&process.health);
        let logs = Arc::clone(&self.logs);
        inner.health_task = Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let message = health
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .snapshot_line();
                logs.info("vpn", message);
            }
        }));
        inner.child = Some(process);
        inner.state = "running".to_string();
        if let Ok(mut health) = inner.tcp_health.lock() {
            *health = TcpHealth::default();
        }
        inner.message = Some(ready_message(config.socks_port));
        inner.last_error = None;
        self.logs.info(
            "vpn",
            format!("fdu-connect 就绪，SOCKS 端口 {}", config.socks_port),
        );
        self.emit(config, &inner);
        Ok(self.snapshot(config, &inner))
    }

    /// 当前托管会话由网关下发的资源；复用模式或未连接时为空。
    pub async fn campus_routes(&self) -> CampusRoutes {
        let inner = self.inner.lock().await;
        inner
            .child
            .as_ref()
            .and_then(|child| child.routes.lock().ok().map(|routes| routes.clone()))
            .unwrap_or_default()
    }

    pub(super) async fn owned_port(&self) -> Option<u16> {
        let mut inner = self.inner.lock().await;
        if matches!(inner.child.as_mut()?.process.try_wait(), Ok(None)) {
            return inner.config.as_ref().map(|config| config.socks_port);
        }
        None
    }

    /// 判断切换配置前是否需要回收此连接。
    pub(super) async fn active(&self) -> bool {
        let inner = self.inner.lock().await;
        inner.child.is_some() || inner.state != "stopped"
    }

    /// 停止校内 VPN。
    pub async fn stop(&self, config: &CampusVpnConfig) -> VpnStatus {
        let mut inner = self.inner.lock().await;
        inner.launch_generation = inner.launch_generation.wrapping_add(1);
        self.notice_exit(config, &mut inner).await;
        if let Some(health) = inner.health.as_ref() {
            let guard = match health.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            self.logs.info("vpn", guard.end_line("停止/重连"));
        }
        if let Err(error) = self.kill_child(&mut inner).await {
            inner.state = "error".into();
            inner.last_error = Some(error.to_string());
            inner.error_kind = Some(VpnErrorKind::Unknown);
            self.emit(config, &inner);
            return self.snapshot(config, &inner);
        }
        inner.health = None;
        if let Ok(mut health) = inner.tcp_health.lock() {
            *health = TcpHealth::default();
        }
        inner.existing = false;
        inner.state = "stopped".to_string();
        inner.pid = None;
        inner.message = None;
        inner.last_error = None;
        self.emit(config, &inner);
        self.logs.info("vpn", "校内 VPN 已停止");
        self.snapshot(config, &inner)
    }

    /// 托管模式测试登录；复用模式仅验证已配置的回环端口。
    pub async fn test(
        &self,
        config: &CampusVpnConfig,
        secrets: &Arc<SecretStore>,
        paths: &AppPaths,
    ) -> CmdResult<VpnTestResult> {
        let mut cancel_rx = self.subscribe()?;
        if !config.managed {
            let port = config.socks_port;
            let result = tokio::select! {
                _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
                result = check_socks5(port) => result,
            };
            return Ok(VpnTestResult {
                ok: result.is_ok(),
                message: match result {
                    Ok(()) => format!("127.0.0.1:{port} SOCKS5 握手通过；未验证远端 / SOCKS5 handshake passed; remote connectivity not tested"),
                    Err(err) => format!("127.0.0.1:{port} SOCKS5 验证失败 / SOCKS5 check failed: {err}"),
                },
                log_lines: Vec::new(),
            });
        }
        child::recover(&paths.vpn_dir, "login-test.pid", None, true).await?;
        let persist_session = {
            let inner = self.inner.lock().await;
            inner
                .config
                .as_ref()
                .is_none_or(|live| session_key(live) != session_key(config))
                || inner.child.is_none()
        };
        let test_port = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await?
            .local_addr()?
            .port();
        let request = LaunchRequest {
            config,
            secrets,
            paths,
            port: test_port,
            forward: None,
            interactive: true,
            testing: true,
            persist_session,
        };
        match self.launch(request, &mut cancel_rx).await {
            Ok(mut process) => {
                let recent = process.recent(10).await;
                process.stop().await?;
                Ok(VpnTestResult {
                    ok: true,
                    message: "登录成功，SOCKS5 就绪 / Signed in and SOCKS5 is ready".to_string(),
                    log_lines: recent,
                })
            }
            Err(error) if error.code == "cleanup" => Err(error),
            Err(error) => Ok(VpnTestResult {
                ok: false,
                message: error.message,
                log_lines: error.detail.into_iter().collect(),
            }),
        }
    }

    /// 回应当前桌面验证码请求。
    pub fn answer_auth(&self, id: &str, code: Option<String>) -> CmdResult<()> {
        self.auth.answer(id, code)
    }

    async fn launch(
        &self,
        request: LaunchRequest<'_>,
        cancel_rx: &mut watch::Receiver<u64>,
    ) -> CmdResult<ManagedProcess> {
        let LaunchRequest {
            config,
            secrets,
            paths,
            port,
            forward,
            interactive,
            testing,
            persist_session,
        } = request;
        if cancel_rx.has_changed().unwrap_or(true) {
            return Err(CommandError::cancelled());
        }
        let atrust = config.protocol == CampusVpnProtocol::ATrust;
        self.logs.info(
            "vpn",
            format!(
                "准备登录：{}，测试={testing}，端口={port}",
                config.protocol.label()
            ),
        );
        let bridged = config.protocol.is_bridged();
        let label = config.protocol.label();
        if bridged && !config.gateway_host_valid() {
            return Err(CommandError::new("vpn", format!("{label} 需要有效的网关域名和端口 / {label} requires a valid gateway hostname and port")));
        }
        let binary = tokio::select! {
            _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
            resolved = resolve_effective_binary(&self.app, config, paths) => resolved,
        }
        .ok_or_else(|| {
            CommandError::new("vpn", "找不到 fdu-connect / fdu-connect binary missing")
        })?;
        if bridged
            && !tokio::select! {
                _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
                supported = supports_bridge(&binary) => supported,
            }
        {
            return Err(CommandError::new("vpn", format!("当前 fdu-connect 不支持 LabVPN 的 {label} 登录，请使用内置版本 / Select the bundled fdu-connect for {label}")));
        }
        let password = match config.protocol {
            CampusVpnProtocol::ATrust => String::new(),
            CampusVpnProtocol::EasyConnect => secrets
                .get(&config.password_key())
                .or_else(|| secrets.get(labvpn_core::config::secret_keys::CAMPUS_PASSWORD))
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    CommandError::new("vpn", "请填写上网密码 / Enter your campus VPN password")
                })?,
            CampusVpnProtocol::MotionPro => secrets
                .get(&config.password_key())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    CommandError::new(
                        "vpn",
                        "请填写统一身份认证密码 / Enter your unified identity password",
                    )
                })?,
        };
        let account = account_fingerprint(config, &password);
        if !testing {
            if let Some(reason) = self.hold.reason(account) {
                return Err(CommandError::new("vpnAuth", reason));
            }
        }
        let totp = config
            .totp_secret_ref
            .as_deref()
            .and_then(|key| secrets.get(key));
        let host = tokio::select! {
            _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
            host = resolve_server_address(config) => host,
        };
        let bind_interface = tokio::select! {
            _ = cancel_rx.changed() => return Err(CommandError::cancelled()),
            interface = tokio::task::spawn_blocking(super::orchestrator::detect_outbound_interface) => interface.ok().flatten(),
        };
        let temporary = TempVpnConfig::write(
            &paths.vpn_dir,
            &build_config_toml(
                config,
                &password,
                totp.as_deref(),
                &host,
                port,
                forward,
                bind_interface.as_deref(),
            ),
        )?;
        let mut command = managed_command(&binary);
        command.arg("-config").arg(&temporary.0);
        command
            .stdin(if bridged {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let key = atrust.then(|| session_key(config));
        if cancel_rx.has_changed().unwrap_or(true) {
            return Err(CommandError::cancelled());
        }
        self.logs.info("vpn", "登录参数已就绪，正在启动连接程序");
        let mut child = command.spawn().map_err(|err| {
            CommandError::new(
                "vpn",
                format!("启动 fdu-connect 失败 / Could not start fdu-connect: {err}"),
            )
        })?;
        let file = paths.vpn_dir.join(if testing {
            "login-test.pid"
        } else {
            "fdu-connect.pid"
        });
        let mut listeners = vec![Listener::local(port)];
        if let Some(forward) = forward {
            listeners.push(match forward.protocol {
                PortForwardProtocol::Tcp => Listener::Tcp(forward.bind),
                PortForwardProtocol::Udp => Listener::Udp(forward.bind),
            });
        }
        let pid = child.id().unwrap_or_default();
        if let Err(err) = child::register(&child, &file, &binary, listeners.clone()) {
            child::terminate(&mut child, "fdu-connect", pid, &[]).await?;
            return Err(err);
        }
        let pid_file = Some(file);
        self.logs
            .info("vpn", format!("登录进程 PID={pid}，等待认证和本地监听"));

        let (sender, mut prompts) = mpsc::channel(1);
        let session_store = key.as_ref().map(|key| (Arc::clone(secrets), key.clone()));
        let mut stdin = child.stdin.take();
        let mut process = ManagedProcess::new(
            binary,
            child,
            pid_file,
            (!testing).then(|| Arc::clone(&self.logs)),
            session_store,
            !testing && persist_session,
            sender,
            config.protocol,
            Arc::clone(&self.exited),
        );

        process.account = account;
        if config.protocol == CampusVpnProtocol::MotionPro {
            process.sign_out = stdin.take();
        }
        if let (Some(stdin), Some(key)) = (stdin.as_mut(), key.as_deref()) {
            let value = secrets.get(key).unwrap_or_default();
            let written = tokio::select! {
                _ = cancel_rx.changed() => Err(CommandError::cancelled()),
                result = write_child_line(stdin, &value) => result,
            };
            if let Err(err) = written {
                process.stop().await?;
                return Err(err);
            }
        }

        let mut temporary = Some(temporary);
        let mut deadline = Instant::now() + Duration::from_secs(45);
        let auth_deadline = Instant::now() + AUTH_TIMEOUT;
        let socks_marker = format!("SOCKS5 server listening on 127.0.0.1:{port}");
        let mut forward_ready = forward.is_none();
        let mut prompts_closed = false;
        let result = loop {
            if cancel_rx.has_changed().unwrap_or(true) {
                break Err(CommandError::cancelled());
            }
            if let Some(status) = match process.process.try_wait() {
                Ok(status) => status,
                Err(err) => break Err(err.into()),
            } {
                break Err(CommandError::new(
                    "vpn",
                    format!("fdu-connect 已退出 / fdu-connect exited ({status})"),
                ));
            }
            let announced = {
                let lines = process.lines.lock().await;
                if !forward_ready {
                    forward_ready = forward.is_some_and(|forward| forward.listener_ready(&lines));
                }
                lines
                    .iter()
                    .any(|line| strip_inner_ts(line.trim()) == socks_marker)
            };
            if announced && !process.listeners.contains(&listeners[0]) {
                process.listeners.push(listeners[0]);
            }
            if forward_ready && forward.is_some() && !process.listeners.contains(&listeners[1]) {
                process.listeners.push(listeners[1]);
            }
            if announced && forward_ready {
                tokio::select! {
                    _ = cancel_rx.changed() => break Err(CommandError::cancelled()),
                    result = check_socks5(port) => if result.is_ok() {break Ok(())},
                }
            }
            if Instant::now() >= deadline {
                let message = if !forward_ready {
                    "校内端口转发未就绪 / Campus forwarding listener did not become ready"
                } else {
                    "等待校内 SOCKS5 就绪超时 / Campus SOCKS5 readiness timed out"
                };
                break Err(CommandError::new("vpn", message));
            }
            tokio::select! {
                _ = cancel_rx.changed() => {
                    break Err(CommandError::new("vpnAuth", "已取消校内 VPN 登录 / Campus VPN sign-in canceled"));
                }
                challenge = prompts.recv(), if !prompts_closed => {
                    let Some(challenge) = challenge else {
                        prompts_closed = true;
                        continue;
                    };
                    let Some(stdin) = stdin.as_mut() else {
                        break Err(CommandError::new("vpnAuth", "认证管道已关闭 / Authentication channel closed"));
                    };
                    // 子进程进入认证时已经读取临时配置。
                    temporary.take();
                    self.logs.info("vpn", "等待用户完成学校认证");
                    let remaining = auth_deadline.saturating_duration_since(Instant::now());
                    let answer = tokio::select! {
                        _ = cancel_rx.changed() => {
                            Err(CommandError::new("vpnAuth", "已取消校内 VPN 登录 / Campus VPN sign-in canceled"))
                        }
                        value = tokio::time::timeout(remaining, self.auth.handle(&self.app, config, challenge, interactive)) =>
                            value.unwrap_or_else(|_| Err(CommandError::new("vpnAuth", "等待 aTrust 认证超时 / aTrust authentication timed out"))),
                        _ = process.process.wait() =>
                            Err(CommandError::new("vpnAuth", "认证进程已退出 / Authentication process exited")),
                    };
                    let answer = match answer {
                        Ok(value) => value,
                        Err(error) => break Err(error),
                    };
                    tokio::select! {
                        _ = cancel_rx.changed() => break Err(CommandError::cancelled()),
                        result = write_child_line(stdin, &answer) => if let Err(err) = result { break Err(err); }
                    }
                    deadline = Instant::now() + Duration::from_secs(45);
                }
                _ = tokio::time::sleep(Duration::from_millis(180)) => {}
            }
        };
        drop(temporary);
        if let Err(error) = result {
            // 主动停止时连接程序也会报告登录中断，所以先取原因再停止。
            if matches!(process.process.try_wait(), Ok(Some(_))) {
                process.drain().await;
            }
            let ending = process.ending();
            process.stop().await?;
            process.drain().await;
            let recent = process.recent(10).await;
            if let Some(ref key) = key {
                if is_session_failure(&error.message, &recent) {
                    let _ = secrets.set(key, "");
                }
            }
            let error = if let Some(ending) = ending {
                self.remember(account, &ending);
                CommandError::new("vpnAuth", ending.message)
            } else if recent.iter().any(|line| {
                line.contains("unknown configuration key") || line.contains("parse config")
            }) {
                CommandError::new(
                    "vpn",
                    "连接配置解析失败 / Could not parse VPN configuration",
                )
            } else if failure_kind(&error.code, &error.message) == VpnErrorKind::Exited {
                // EasyConnect 退出码不区分登录失败和网络失败，使用最后一个已知原因。
                match recent
                    .iter()
                    .rev()
                    .map(|line| failure_kind("vpn", line))
                    .find(|kind| matches!(kind, VpnErrorKind::SignIn | VpnErrorKind::Network))
                {
                    Some(VpnErrorKind::SignIn) => CommandError::new(
                        "vpnAuth",
                        "登录失败，请检查账号和密码 / Check your VPN credentials",
                    ),
                    Some(VpnErrorKind::Network) => CommandError::new(
                        "vpn",
                        "无法连接 VPN 网关 / Could not reach the VPN gateway",
                    ),
                    _ => error,
                }
            } else {
                error
            };
            self.logs.warn(
                "vpn",
                format!("登录未完成，已回收 PID={pid}：{}", safe_error(&error)),
            );
            return Err(error.with_detail(recent.join(" | ")));
        }
        self.logs
            .info("vpn", format!("登录就绪，握手通过 PID={pid}"));
        self.hold.clear();
        // testing 模式只在连接就绪成功后再落盘 buffered session。
        if testing && persist_session {
            if let Some(ref key) = key {
                if let Some(value) = process.take_buffered_session() {
                    if value.len() <= 512 * 1024 && secrets.set(key, &value).is_err() {
                        self.logs.warn(
                            "vpn",
                            "无法保存 aTrust 会话 / Could not save the aTrust session",
                        );
                    }
                }
            }
        }
        Ok(process)
    }

    fn port_error(
        &self,
        config: &CampusVpnConfig,
        inner: &mut Inner,
        detail: String,
    ) -> CommandError {
        let message = format!(
            "校内 SOCKS5 127.0.0.1:{} 不可用 / Campus SOCKS5 unavailable: {detail}",
            config.socks_port
        );
        self.startup_error(
            config,
            inner,
            CommandError::new(
                if config.managed {
                    "port"
                } else {
                    "reuseUnavailable"
                },
                message,
            ),
        )
    }

    fn startup_error(
        &self,
        config: &CampusVpnConfig,
        inner: &mut Inner,
        error: CommandError,
    ) -> CommandError {
        inner.error_kind = Some(failure_kind(&error.code, &error.message));
        inner.state = "error".into();
        inner.existing = false;
        inner.last_error = Some(error.message.clone());
        self.emit(config, inner);
        error
    }

    async fn kill_child(&self, inner: &mut Inner) -> CmdResult<()> {
        if let Some(child) = inner.child.as_mut() {
            self.logs.info(
                "vpn",
                format!("回收 fdu-connect PID={}，等待注销和端口释放", child.pid),
            );
            child.stop().await?;
        }
        inner.clear_child();
        Ok(())
    }

    fn snapshot(&self, config: &CampusVpnConfig, inner: &Inner) -> VpnStatus {
        VpnStatus {
            enabled: config.enabled,
            state: if config.enabled {
                inner.state.clone()
            } else {
                "disabled".into()
            },
            error_kind: (config.enabled && inner.state == "error")
                .then_some(inner.error_kind.unwrap_or(VpnErrorKind::Unknown)),
            managed: config.managed,
            socks_port: config.socks_port,
            binary_path: inner
                .binary_path
                .as_ref()
                .map(|path| path.display().to_string()),
            pid: inner.pid,
            message: inner.message.clone(),
            last_error: inner.last_error.clone(),
            existing_instance: inner.existing,
        }
    }

    fn emit(&self, config: &CampusVpnConfig, inner: &Inner) {
        events::emit(&self.app, self.status_event, self.snapshot(config, inner));
    }
}

fn failure_kind(code: &str, message: &str) -> VpnErrorKind {
    use VpnErrorKind::*;
    let value = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| value.contains(word));
    match code {
        "reuseUnavailable" => ReuseUnavailable,
        "port" | "vpnForward" => PortBusy,
        _ if has(&["取消", "cancel"]) => Cancelled,
        _ if has(&[
            "dial ",
            "no such host",
            "connection refused",
            "unreachable",
            "could not reach",
            "gateway is unavailable",
            "网关暂时不可用",
            "无法连接 vpn 网关",
            "x509:",
            "证书校验",
            "网关连接失败",
            "reset by peer",
        ]) =>
        {
            Network
        }
        _ if has(&[
            "超时",
            "timeout",
            "timed out",
            "deadline exceeded",
            "未就绪",
        ]) =>
        {
            Timeout
        }
        _ if has(&["已退出", " exited", "进程退出"]) => Exited,
        "vpnAuth" => SignIn,
        _ if has(&[
            "密码",
            "password",
            "会话",
            "验证码",
            "认证失败",
            "登录失败",
            "authentication failed",
            "cannot login",
        ]) =>
        {
            SignIn
        }
        _ => Unknown,
    }
}

fn ready_message(port: u16) -> String {
    format!("校内 SOCKS5 127.0.0.1:{port} 就绪 / Campus SOCKS5 ready")
}

fn binary_candidates(
    app: &AppHandle,
    config: &CampusVpnConfig,
    paths: &AppPaths,
) -> (Option<PathBuf>, Vec<PathBuf>) {
    let file_name = if cfg!(windows) {
        "fdu-connect.exe"
    } else {
        "fdu-connect"
    };
    let custom = config
        .binary_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let mut fallbacks: Vec<PathBuf> = Vec::new();
    // App 内置（Release 打包）：优先于系统安装，保证开箱即用
    if let Some(bundled) = crate::services::core_bin::bundled_sidecar(app, "fdu-connect") {
        fallbacks.push(bundled);
    }
    if cfg!(debug_assertions) {
        fallbacks.push(crate::services::core_bin::dev_binaries_dir().join(file_name));
    }
    fallbacks.push(paths.bin_dir.join(file_name));
    if let Some(home) = home_dir() {
        fallbacks.push(home.join("LocalDocuments/fdu-connect").join(file_name));
        fallbacks.push(home.join(".local/bin").join(file_name));
        fallbacks.push(home.join("fdu-connect").join(file_name));
    }
    fallbacks.push(PathBuf::from("/usr/local/bin").join(file_name));
    fallbacks.push(PathBuf::from("/opt/fdu-connect").join(file_name));
    fallbacks.push(PathBuf::from("/usr/bin").join(file_name));
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            fallbacks.push(dir.join(file_name));
        }
    }
    (custom, fallbacks)
}

/// 解析 fdu-connect 可执行文件。
///
/// 优先级：用户显式指定 → App 内置（打包） → 应用数据目录 → 系统常见路径 → PATH。
pub fn resolve_binary(
    app: &AppHandle,
    config: &CampusVpnConfig,
    paths: &AppPaths,
) -> Option<PathBuf> {
    let (custom, fallbacks) = binary_candidates(app, config, paths);
    if let Some(path) = custom {
        if is_usable(&path) {
            return Some(path);
        }
    }
    fallbacks.into_iter().find(|candidate| is_usable(candidate))
}

/// 按协议解析可用的 fdu-connect 可执行文件。
///
/// aTrust 与 MotionPro 需要带 LabVPN 桥接的版本：用户自定义的 `binary_path` 为空或不支持时，
/// 自动选用随 App 打包或开发目录中的 sidecar。
pub(crate) async fn resolve_effective_binary(
    app: &AppHandle,
    config: &CampusVpnConfig,
    paths: &AppPaths,
) -> Option<PathBuf> {
    let (custom, fallbacks) = binary_candidates(app, config, paths);
    if config.protocol.is_bridged() {
        if let Some(path) = custom.as_ref().filter(|path| is_usable(path)) {
            if supports_bridge(path).await {
                return Some(path.clone());
            }
        }
        for candidate in &fallbacks {
            if is_usable(candidate) && supports_bridge(candidate).await {
                return Some(candidate.clone());
            }
        }
    }
    if let Some(path) = custom.filter(|path| is_usable(path)) {
        return Some(path);
    }
    fallbacks.into_iter().find(|candidate| is_usable(candidate))
}

/// 二进制和启动项仅用于诊断，SOCKS5 握手不识别服务归属。
pub async fn detect_existing(state: &AppState, config: &AppConfig) -> ExistingVpn {
    let engine = state.engine.status().await;
    let port = config.campus_vpn.socks_port;
    let socks_port = if port != 0
        && !super::ports::campus_conflicts_with_core(port, &config.engine, &engine)
        && check_socks5(port).await.is_ok()
    {
        Some(port)
    } else {
        None
    };
    let binary_path = resolve_effective_binary(&state.app, &config.campus_vpn, &state.paths)
        .await
        .map(|path| path.display().to_string());
    let service_label = tokio::task::spawn_blocking(fdu_service_label)
        .await
        .ok()
        .flatten();
    ExistingVpn {
        binary_path,
        socks_port,
        running: socks_port.is_some(),
        service_label,
    }
}

/// 清理上次异常退出遗留的 `fdu-connect` 进程与临时配置文件。
pub async fn cleanup_stale_vpn(vpn_dir: &Path, binary: Option<&Path>) -> CmdResult<()> {
    // 常驻进程停止失败时也要单独回收上次的测试登录。
    let managed = child::recover(vpn_dir, "fdu-connect.pid", binary, true).await;
    let test = child::recover(vpn_dir, "login-test.pid", binary, true).await;
    managed.and(test)?;
    if vpn_dir.try_exists()? {
        for entry in std::fs::read_dir(vpn_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("config-") && name.ends_with(".toml") {
                super::engine::secure_remove(&entry.path());
                child::remove(&entry.path());
            }
        }
    }
    Ok(())
}

fn fdu_service_label() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let output = crate::platform::hidden_command("launchctl")
            .arg("list")
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.split_whitespace().last() == Some("com.fdu-connect"))
            .then(|| "com.fdu-connect".to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    None
}

fn is_usable(path: &Path) -> bool {
    path.is_file()
        && std::fs::metadata(path)
            .map(|metadata| metadata.len() > 0)
            .unwrap_or(false)
}

struct TempVpnConfig(PathBuf);

impl TempVpnConfig {
    fn write(dir: &Path, content: &str) -> CmdResult<Self> {
        use std::io::Write;

        let path = dir.join(format!("config-{}.toml", uuid::Uuid::new_v4()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(super::engine::O_NOFOLLOW_FLAG);
        }
        let mut file = options.open(&path)?;
        let temporary = Self(path);
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(temporary)
    }
}

impl Drop for TempVpnConfig {
    fn drop(&mut self) {
        super::engine::secure_remove(&self.0);
    }
}

struct LaunchRequest<'a> {
    config: &'a CampusVpnConfig,
    secrets: &'a Arc<SecretStore>,
    paths: &'a AppPaths,
    port: u16,
    forward: Option<ManagedForward>,
    interactive: bool,
    testing: bool,
    persist_session: bool,
}

type VpnLines = Arc<Mutex<Vec<String>>>;
type EndingSlot = std::sync::Mutex<Option<Ending>>;

/// 等待 MotionPro 注销会话的时间，超时后直接结束进程。
const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(3);

/// 网关资源清单的长度上限，正常情况只有几十 KB。
const MAX_ROUTES_LINE: usize = 1024 * 1024;

fn parse_routes(body: &str) -> Option<CampusRoutes> {
    if body.len() > MAX_ROUTES_LINE {
        return None;
    }
    serde_json::from_str(body).ok()
}

/// 保存网关资源。日志只记数量，不记录内网地址。
fn store_routes(body: &str, slot: &std::sync::Mutex<CampusRoutes>, logs: Option<&LogStore>) {
    let Some(routes) = parse_routes(body) else {
        if let Some(logs) = logs {
            logs.warn(
                "vpn",
                "无法识别网关下发的校内资源 / Could not read the campus resources from the gateway",
            );
        }
        return;
    };
    if let Some(logs) = logs {
        logs.info(
            "vpn",
            format!(
                "网关下发校内资源：域名 {} 条，网段 {} 条 / Campus resources received: {} domains, {} networks",
                routes.domains.len(),
                routes.cidrs.len(),
                routes.domains.len(),
                routes.cidrs.len()
            ),
        );
    }
    *slot.lock().unwrap_or_else(|err| err.into_inner()) = routes;
}

struct ManagedProcess {
    binary: PathBuf,
    process: Child,
    pid: u32,
    listeners: Vec<Listener>,
    pid_file: Option<PathBuf>,
    /// 登录所用账号的指纹
    account: u64,
    /// 保持打开的标准输入；关闭后 MotionPro 注销会话并退出
    sign_out: Option<ChildStdin>,
    ending: Arc<EndingSlot>,
    buffered_session: Arc<std::sync::Mutex<Option<String>>>,
    routes: Arc<std::sync::Mutex<CampusRoutes>>,
    lines: VpnLines,
    health: Arc<std::sync::Mutex<VpnHealth>>,
    readers: tokio::task::JoinHandle<()>,
}

impl ManagedProcess {
    #[allow(clippy::too_many_arguments)]
    fn new(
        binary: PathBuf,
        mut process: Child,
        pid_file: Option<PathBuf>,
        logs: Option<Arc<LogStore>>,
        session: Option<(Arc<SecretStore>, String)>,
        persist_immediately: bool,
        prompts: mpsc::Sender<Challenge>,
        protocol: CampusVpnProtocol,
        exited: Arc<Notify>,
    ) -> Self {
        let atrust = protocol == CampusVpnProtocol::ATrust;
        let lines = Arc::new(Mutex::new(Vec::new()));
        let health = Arc::new(std::sync::Mutex::new(VpnHealth::default()));
        let ending = Arc::new(EndingSlot::default());
        let buffered_session = Arc::new(std::sync::Mutex::new(None));
        let routes = Arc::new(std::sync::Mutex::new(CampusRoutes::default()));
        let stream_routes = Arc::clone(&routes);
        let stream_lines = Arc::clone(&lines);
        let stream_health = Arc::clone(&health);
        let stream_ending = Arc::clone(&ending);
        let stream_buffered = Arc::clone(&buffered_session);
        let stdout = process.stdout.take();
        let stderr = process.stderr.take();
        let session_for_stdout = session.clone();
        let session_for_stderr = session;
        let logs_for_stderr = logs.clone();
        let stderr_lines = Arc::clone(&lines);
        let stderr_health = Arc::clone(&health);
        let stderr_ending = Arc::clone(&ending);
        let readers = tokio::spawn(async move {
            let stdout_reader = async {
                if let Some(stdout) = stdout {
                    let mut reader = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        // 认证指令和会话密钥只进入进程管道。
                        if let Some(body) = line.strip_prefix("LABVPN_AUTH ") {
                            if atrust {
                                if let Ok(challenge) = serde_json::from_str(body) {
                                    let _ = prompts.send(challenge).await;
                                }
                            }
                        } else if let Some(value) = line.strip_prefix("LABVPN_SESSION ") {
                            if value.len() <= 512 * 1024 {
                                if persist_immediately {
                                    if let Some((store, key)) = &session_for_stdout {
                                        if store.set(key, value).is_err() {
                                            if let Some(logs) = &logs {
                                                logs.warn("vpn", "无法保存 aTrust 会话 / Could not save the aTrust session");
                                            }
                                        }
                                    }
                                } else if let Ok(mut slot) = stream_buffered.lock() {
                                    *slot = Some(value.to_string());
                                }
                            }
                        } else if let Some(body) = line.strip_prefix("LABVPN_ROUTES ") {
                            store_routes(body, &stream_routes, logs.as_deref());
                        } else {
                            record_vpn_line(
                                &line,
                                &stream_lines,
                                logs.as_deref(),
                                &stream_health,
                                protocol,
                                session_for_stdout.as_ref().filter(|_| persist_immediately),
                                &stream_ending,
                            )
                            .await;
                        }
                    }
                }
            };
            let stderr_reader = async {
                if let Some(stderr) = stderr {
                    let mut reader = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        record_vpn_line(
                            &line,
                            &stderr_lines,
                            logs_for_stderr.as_deref(),
                            &stderr_health,
                            protocol,
                            session_for_stderr.as_ref().filter(|_| persist_immediately),
                            &stderr_ending,
                        )
                        .await;
                    }
                }
            };
            tokio::join!(stdout_reader, stderr_reader);
            exited.notify_one();
        });
        Self {
            binary,
            pid: process.id().unwrap_or_default(),
            listeners: vec![],
            process,
            pid_file,
            account: 0,
            sign_out: None,
            ending,
            buffered_session,
            routes,
            lines,
            health,
            readers,
        }
    }

    /// 登录失败或会话结束的原因。
    fn ending(&self) -> Option<Ending> {
        self.ending
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    /// 等读取任务处理完剩余输出，原因往往在最后一行。
    async fn drain(&mut self) {
        if !self.readers.is_finished() {
            let _ = tokio::time::timeout(Duration::from_millis(300), &mut self.readers).await;
        }
    }

    async fn reusable(&mut self, port: u16, cancel: &mut watch::Receiver<u64>) -> CmdResult<bool> {
        if matches!(self.process.try_wait(), Ok(None))
            && tokio::select! {
                _ = cancel.changed() => return Err(CommandError::cancelled()),
                result = check_socks5(port) => result.is_ok(),
            }
            && matches!(self.process.try_wait(), Ok(None))
        {
            return Ok(true);
        }
        self.stop().await?;
        Ok(false)
    }

    /// 停止进程并清理进程标识文件。
    async fn stop(&mut self) -> CmdResult<()> {
        // 直接结束进程会让账号在网关上继续占用在线名额，先给它时间注销。
        if self.sign_out.take().is_some() {
            let _ = tokio::time::timeout(SIGN_OUT_TIMEOUT, self.process.wait()).await;
        }
        if let Some(path) = &self.pid_file {
            child::terminate_recorded(
                &mut self.process,
                "fdu-connect",
                self.pid,
                &self.listeners,
                path,
            )
            .await?;
        } else {
            child::terminate(&mut self.process, "fdu-connect", self.pid, &self.listeners).await?;
        }
        self.pid_file = None;
        self.listeners.clear();
        Ok(())
    }

    fn take_buffered_session(&self) -> Option<String> {
        self.buffered_session
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    async fn recent(&self, limit: usize) -> Vec<String> {
        self.lines
            .lock()
            .await
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        self.readers.abort();
    }
}

fn is_session_failure(message: &str, recent: &[String]) -> bool {
    const MARKERS: &[&str] = &[
        "session expired",
        "errsessioninvalid",
        "authentication",
        "session invalid",
        "登录会话已过期",
        "会话无效",
        "10000004",
        "75500002",
    ];
    let combined = std::iter::once(message)
        .chain(recent.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase();
    MARKERS.iter().any(|marker| combined.contains(marker))
}

fn redact_url_queries(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("http://").or_else(|| rest.find("https://")) {
        // 如果同时存在 http:// 与 https://，选更靠前的那个
        let pos = match (rest.find("http://"), rest.find("https://")) {
            (Some(a), Some(b)) => a.min(b),
            _ => pos,
        };
        out.push_str(&rest[..pos]);
        let after_scheme = &rest[pos..];
        let url_end = after_scheme
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | ']' | '>' | ','))
            .unwrap_or(after_scheme.len());
        let url = &after_scheme[..url_end];
        if let Some((base, _query)) = url.split_once('?') {
            out.push_str(base);
            out.push_str("?***");
        } else {
            out.push_str(url);
        }
        rest = &after_scheme[url_end..];
    }
    out.push_str(rest);
    out
}

fn redact_kv_token(line: &str, key_lower: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(idx) = lower.find(key_lower) else {
            out.push_str(rest);
            break;
        };
        let prefix_ok = idx == 0
            || !rest[..idx]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !prefix_ok {
            out.push_str(&rest[..idx + key_lower.len()]);
            rest = &rest[idx + key_lower.len()..];
            continue;
        }
        let key_end = idx + key_lower.len();
        out.push_str(&rest[..key_end]);
        out.push_str("***");
        let tail = &rest[key_end..];
        let val_end = if let Some(quote) = tail.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            tail[1..].find(quote).map_or(tail.len(), |i| i + 2)
        } else {
            tail.find(|ch: char| ch.is_whitespace() || matches!(ch, '&' | '"' | '\'' | ',' | ';'))
                .unwrap_or(tail.len())
        };
        rest = &tail[val_end..];
    }
    out
}

/// 脱敏 fdu-connect 输出中的敏感凭据、URL query 参数和会话标识。
pub(crate) fn redact_sensitive_vpn_line(line: &str) -> String {
    let mut out = redact_url_queries(line);
    // 有些网关用冒号或带空格的配置行回显凭据。
    for key in ["password:", "password =", "session_id:", "secret:", "totp:"] {
        let lower = out.to_ascii_lowercase();
        if let Some((pos, _)) = lower.match_indices(key).find(|(pos, _)| {
            !lower[..*pos].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        }) {
            out.truncate(pos + key.len());
            out.push_str(" ***");
        }
    }
    for marker in ["LABVPN_SESSION ", "LABVPN_AUTH ", "LABVPN_ROUTES "] {
        if let Some(pos) = out.find(marker) {
            out.truncate(pos + marker.len());
            out.push_str("***");
        }
    }
    for prefix in ["Update TWFID:", "TWFID:", "Token:", "Server session ID:"] {
        if let Some(pos) = out.find(prefix) {
            out.truncate(pos + prefix.len());
            out.push_str(" ***");
        }
    }
    for key in [
        "session=",
        "session_id=",
        "sid=",
        "signkey=",
        "sign_key=",
        "ticket=",
        "twfid=",
        "cookie=",
        "password=",
        "totp=",
        "token=",
        "secret=",
    ] {
        out = redact_kv_token(&out, key);
    }
    out
}

/// 应用层错误可能同时含 URL 和凭据字段。
pub(crate) fn safe_error(error: impl std::fmt::Display) -> String {
    redact_sensitive_vpn_line(&labvpn_core::conn_log::redact_urls(&error.to_string()))
}

async fn record_vpn_line(
    line: &str,
    lines: &VpnLines,
    logs: Option<&LogStore>,
    health: &std::sync::Mutex<VpnHealth>,
    protocol: CampusVpnProtocol,
    session: Option<&(Arc<SecretStore>, String)>,
    ending: &EndingSlot,
) {
    let message = strip_inner_ts(line.trim());
    if protocol == CampusVpnProtocol::EasyConnect && message.starts_with("TWFID:") {
        return;
    }
    let ended = vpn_ending::recognize(protocol, message);
    let level = ended.as_ref().map(|_| "error");
    let owned = match ended {
        Some(found) => {
            if found.next == NextStep::DiscardSession {
                if let Some((store, key)) = session {
                    let _ = store.set(key, "");
                }
            }
            let message = found.message.clone();
            *ending.lock().unwrap_or_else(|err| err.into_inner()) = Some(found);
            message
        }
        None => redact_sensitive_vpn_line(line),
    };
    let safe = owned.as_str();
    if let Some(logs) = logs {
        let event = classify_vpn_line(
            safe,
            &mut health.lock().unwrap_or_else(|err| err.into_inner()),
        );
        match event {
            Some(("warn", event)) => logs.warn("vpn", event),
            Some((_, event)) => logs.info("vpn", event),
            None => {}
        }
        match level.unwrap_or_else(|| vpn_log_level(safe)) {
            "error" => logs.error("vpn", safe),
            "warn" => logs.warn("vpn", safe),
            _ => logs.info("vpn", safe),
        }
    }
    let mut buffer = lines.lock().await;
    if buffer.len() == 200 {
        buffer.remove(0);
    }
    buffer.push(owned);
}

async fn write_child_line(stdin: &mut tokio::process::ChildStdin, value: &str) -> CmdResult<()> {
    tokio::time::timeout(Duration::from_secs(5), async {
        stdin.write_all(value.as_bytes()).await?;
        stdin.write_all(b"\n").await
    })
    .await
    .map_err(|_| {
        CommandError::new("vpnAuth", "认证管道超时 / Authentication channel timed out")
    })??;
    Ok(())
}

/// 同一网关的同一组账号密码得到相同的值，只在内存中比较。
fn account_fingerprint(config: &CampusVpnConfig, password: &str) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    (
        config.protocol.label(),
        config.server.trim().to_ascii_lowercase(),
        config.port,
        config.username.trim(),
        password,
    )
        .hash(&mut hasher);
    hasher.finish()
}

/// 测试登录与正在使用的会话的关系。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum LiveSession {
    /// 互不影响，可以另外登录
    Separate,
    /// 账号密码相同，检查现有会话即可
    SameSignIn,
    /// 账号相同但密码已改，重新登录会把现有会话顶下线
    SameAccount,
}

/// 比较正在使用的会话与准备测试的登录，参数都是连接设置和账号指纹。
fn live_session(live: (&CampusVpnConfig, u64), next: (&CampusVpnConfig, u64)) -> LiveSession {
    let same_account = [live.0, next.0]
        .iter()
        .all(|config| config.protocol == CampusVpnProtocol::MotionPro)
        && live
            .0
            .server
            .trim()
            .eq_ignore_ascii_case(next.0.server.trim())
        && live.0.username.trim() == next.0.username.trim();
    match (same_account, live.1 == next.1) {
        (false, _) => LiveSession::Separate,
        (true, true) => LiveSession::SameSignIn,
        (true, false) => LiveSession::SameAccount,
    }
}

pub(crate) fn session_key(config: &CampusVpnConfig) -> String {
    format!(
        "campus_vpn.atrust:{}:{}:{}",
        config.server.trim().to_ascii_lowercase(),
        config.port,
        config.login_domain.trim()
    )
}

fn managed_command(binary: &Path) -> Command {
    let mut command = fdu_command(binary);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("FDU_CONNECT_")
        {
            command.env_remove(key);
        }
    }
    command.env("LABVPN_FDU_MANAGED", "1");
    command
}

async fn supports_bridge(binary: &Path) -> bool {
    let mut command = managed_command(binary);
    let Ok(mut child) = command
        .kill_on_drop(true)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let pid = child.id().unwrap_or_default();
    let output = async {
        child::supervise(&child);
        let mut bytes = Vec::new();
        let stdout = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        stdout.take(4096).read_to_end(&mut bytes).await?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>(
            status.success()
                && String::from_utf8_lossy(&bytes)
                    .trim()
                    .ends_with(BRIDGE_VERSION),
        )
    };
    match tokio::time::timeout(Duration::from_secs(4), output).await {
        Ok(Ok(supported)) => supported,
        _ => {
            let _ = child::terminate(&mut child, "fdu-connect", pid, &[]).await;
            false
        }
    }
}

pub(super) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// 解析 VPN 服务器地址：优先用户指定 IP，其次系统解析（避开 fake-ip）。
async fn resolve_server_address(config: &CampusVpnConfig) -> String {
    // 证书按域名签发，连接程序自己选择可用的地址。
    if config.protocol.is_bridged() {
        return config.server.trim().to_string();
    }
    if let Some(override_ip) = config.server_ip_override.as_deref() {
        let trimmed = override_ip.trim();
        if !trimmed.is_empty() && trimmed.parse::<std::net::IpAddr>().is_ok() {
            return trimmed.to_string();
        }
    }
    let host = config.server.trim();
    if host.is_empty() {
        return host.to_string();
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host.to_string();
    }
    match tokio::net::lookup_host((host, config.port)).await {
        Ok(addrs) => {
            let mut non_fake: Vec<std::net::IpAddr> = Vec::new();
            for addr in addrs {
                let ip = addr.ip();
                let fake = match ip {
                    std::net::IpAddr::V4(v4) => {
                        let octets = v4.octets();
                        octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)
                    }
                    std::net::IpAddr::V6(_) => false,
                };
                if !fake {
                    non_fake.push(ip);
                }
            }
            if let Some(ip) = non_fake
                .iter()
                .find(|ip| ip.is_ipv4())
                .or_else(|| non_fake.first())
            {
                ip.to_string()
            } else {
                log::warn!("VPN 服务器仅解析到 fake-ip 或空结果，回退使用域名");
                host.to_string()
            }
        }
        Err(err) => {
            log::warn!("解析 VPN 服务器域名失败，使用域名：{err}");
            host.to_string()
        }
    }
}

/// 生成 fdu-connect 的 config.toml。
fn build_config_toml(
    config: &CampusVpnConfig,
    password: &str,
    totp: Option<&str>,
    server_address: &str,
    socks_port: u16,
    forward: Option<ManagedForward>,
    bind_interface: Option<&str>,
) -> String {
    let atrust = config.protocol == CampusVpnProtocol::ATrust;
    let bridged = config.protocol.is_bridged();
    // 只有 EasyConnect 使用动态口令，其余协议不把密钥写进临时文件。
    let totp = totp.filter(|_| !bridged);
    let custom_domains = config
        .custom_proxy_domains
        .iter()
        .filter(|_| !atrust)
        .map(|domain| format!("    \"{}\",", escape_toml(domain)))
        .collect::<Vec<_>>()
        .join("\n");
    let port_forwarding = forward
        .map(|forward| {
            let protocol = forward.protocol_name().to_ascii_lowercase();
            format!(
                "[[port_forwarding]]\nnetwork_type = \"{protocol}\"\nbind_address = \"{}\"\nremote_address = \"{}\"",
                forward.bind,
                forward.remote,
            )
        })
        .unwrap_or_else(|| "port_forwarding = []".to_string());
    let bind_iface = escape_toml(bind_interface.unwrap_or("").trim());
    format!(
        r#"protocol = "{protocol}"
username = "{username}"
password = "{password}"
totp_secret = "{totp}"
cert_file = ""
cert_password = ""
auth_type = "{auth_type}"
login_domain = "{login_domain}"
client_data_file = ""

# 进阶设置（由 LabVPN 生成）
server_address = "{server_address}"
server_port = {server_port}
disable_server_config = false
skip_domain_resource = false
disable_fdu_config = {disable_fdu_config}
disable_remote_dns = {disable_remote_dns}
disable_multi_line = false
proxy_all = {proxy_all}
socks_bind = "127.0.0.1:{socks_port}"
socks_user = ""
socks_passwd = ""
http_bind = ""
shadowsocks_url = ""
dial_direct_proxy = ""
bind_interface = "{bind_iface}"
auto_detect_interface = true
tcp_tunnel_mode = false
tun_mode = false
add_route = false
dns_ttl = 3600
disable_keep_alive = {disable_keep_alive}
remote_dns_server = "{remote_dns}"
secondary_dns_server = "auto"
dns_server_bind = ""
local_dns_server = "{local_dns}"
dns_hijack = false
fake_ip = false
debug_dump = false

custom_dns = []

custom_proxy_domain = [
{custom_domains}
]

{port_forwarding}
"#,
        protocol = match config.protocol {
            CampusVpnProtocol::EasyConnect => "easyconnect",
            CampusVpnProtocol::ATrust => "atrust",
            CampusVpnProtocol::MotionPro => "motionpro",
        },
        auth_type = if atrust { "labvpn/browser" } else { "" },
        login_domain = escape_toml(config.login_domain.trim()),
        username = if atrust {
            String::new()
        } else {
            escape_toml(&config.username)
        },
        password = if atrust {
            String::new()
        } else {
            escape_toml(password)
        },
        totp = escape_toml(totp.unwrap_or("")),
        server_address = escape_toml(server_address),
        server_port = config.port,
        proxy_all = match config.protocol {
            CampusVpnProtocol::EasyConnect => config.proxy_all,
            CampusVpnProtocol::ATrust => false,
            CampusVpnProtocol::MotionPro => true,
        },
        disable_fdu_config = config.disable_fdu_config || bridged,
        disable_remote_dns = config.disable_fdu_dns,
        disable_keep_alive = !bridged,
        remote_dns = if bridged {
            "auto"
        } else {
            defaults::CAMPUS_DNS
        },
        local_dns = config.gateway_dns().unwrap_or_default(),
        socks_port = socks_port,
        custom_domains = custom_domains,
        port_forwarding = port_forwarding,
        bind_iface = bind_iface,
    )
}

/// TOML 基本字符串转义。
fn escape_toml(input: &str) -> String {
    input
        .chars()
        .flat_map(|ch| match ch {
            '\\' => vec!['\\', '\\'],
            '"' => vec!['\\', '"'],
            '\n' => vec!['\\', 'n'],
            '\r' => vec!['\\', 'r'],
            '\t' => vec!['\\', 't'],
            other => vec![other],
        })
        .collect()
}

/// 启动自动重连监控（每 15 秒检查一次 KeepAlive 连续失败次数，连接程序退出时立即检查）。
pub fn spawn_health_monitor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            tokio::select! {
                _ = state.vpn.exited.notified() => {},
                _ = state.tongji.exited.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(15)) => {},
            }
            let Some(_operation) = state.background_turn().await else {
                continue;
            };
            let config = state.config_snapshot();
            if config.campus_vpn.enabled {
                let primary = monitor_one(&state, &config, false);
                let second = monitor_one(&state, &config, true);
                tokio::join!(primary, second);
            }
        }
    });
}

/// 一条连接失败时只调整自己的组，另一条连接和核心保持运行。
async fn monitor_one(state: &AppState, config: &AppConfig, second: bool) {
    let epoch = state.disconnect_epoch.current();
    if second && !config.dual_campus() {
        return;
    }
    let tongji = config.tongji_vpn.connection();
    let (manager, profile, paths) = if second {
        (&state.tongji, &tongji, &state.tongji_paths)
    } else {
        (&state.vpn, &config.campus_vpn, &state.paths)
    };
    // 等待用户应用设置，禁止看门狗提前用新端口或账号接管旧规则。
    if manager.configuration_changed(profile).await {
        return;
    }
    let before = manager.status(profile).await;
    let ended = manager.ended.swap(false, Ordering::AcqRel);
    if !second
        && config.dual_campus()
        && profile.auto_detect_campus
        && profile.skip_when_on_campus
        && state.last_campus().await.is_some_and(|s| s.on_campus)
    {
        return;
    }
    if profile.managed {
        let Ok(mut cancel) = manager.subscribe() else {
            return;
        };
        tokio::select! {
            _ = cancel.changed() => return,
            _ = manager.tcp_keepalive_tick() => {}
        }
        let restarted = manager
            .auto_restart_if_needed(profile, &state.secrets, paths)
            .await;
        let after = manager.status(profile).await;
        if !restarted && !ended && before.state == after.state {
            return;
        }
        if !restarted && after.state != "error" {
            return;
        }
    } else if config.dual_campus() && matches!(before.state.as_str(), "reusing" | "error") {
        // 复用端口只做 SOCKS 握手，不访问校内地址。
        let Ok(mut cancel) = manager.subscribe() else {
            return;
        };
        let online = tokio::select! {
            _ = cancel.changed() => return,
            result = check_socks5(profile.socks_port) => result.is_ok(),
        };
        if online == super::dual::ready(&before) {
            return;
        }
        let _ = manager.start(profile, &state.secrets, paths, false).await;
    } else {
        return;
    }
    let online = super::dual::ready(&manager.status(profile).await);
    let Ok(result) = state
        .disconnect_epoch
        .until(epoch, async {
            if second {
                super::dual::select_tongji(state, online).await
            } else if online {
                state.engine.apply_campus_target(false).await
            } else {
                super::dual::unavailable(state, config).await
            }
        })
        .await
    else {
        return;
    };
    if let Err(err) = result {
        state.logs.warn(
            "vpn",
            format!("校内组切换失败 / Campus route switch failed: {err}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn campus_port_checks_protocol_not_just_tcp() {
        for (reply, expected) in [([5, 0], true), ([5, 2], false), (*b"HT", false)] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut greeting = [0; 3];
                stream.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                stream.write_all(&reply).await.unwrap();
            });
            assert_eq!(check_socks5(port).await.is_ok(), expected);
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn wildcard_socks5_listener_is_reusable() {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, addr) = listener.accept().await.unwrap();
            assert!(addr.ip().is_loopback());
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&[5, 0]).await.unwrap();
        });
        check_socks5(port).await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn silent_local_listener_does_not_appear_ready() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let error = connect_socks5(
            listener.local_addr().unwrap().port(),
            Duration::from_millis(50),
        )
        .await
        .unwrap_err();
        assert!(error.contains("timed out"));
    }

    #[test]
    fn fake_connector() {
        if std::env::var_os("LABVPN_TEST_CONNECTOR").is_some() {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    #[tokio::test]
    async fn cancellation_covers_active_login_and_the_gap_before_the_next_login() {
        let (signal, _) = watch::channel(0);
        let mut active = CancelLogin::subscribe(&signal).unwrap();
        let cancel = CancelLogin::begin(&signal);
        tokio::time::timeout(Duration::from_millis(200), active.changed())
            .await
            .unwrap()
            .unwrap();
        let quit = CancelLogin::begin(&signal);
        drop(cancel);
        assert!(CancelLogin::subscribe(&signal).is_err());
        drop(quit);
        assert!(CancelLogin::subscribe(&signal).is_ok());
    }

    #[tokio::test]
    async fn managed_session_reuses_only_a_responsive_connector() {
        for protocol in [
            CampusVpnProtocol::EasyConnect,
            CampusVpnProtocol::ATrust,
            CampusVpnProtocol::MotionPro,
        ] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let binary = std::env::current_exe().unwrap();
            let child = Command::new(&binary)
                .args(["--exact", "services::vpn::tests::fake_connector"])
                .env("LABVPN_TEST_CONNECTOR", "1")
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            child::supervise(&child);
            let mut process = ManagedProcess::new(
                binary,
                child,
                None,
                None,
                None,
                false,
                mpsc::channel(1).0,
                protocol,
                Arc::default(),
            );
            let answer = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.read_exact(&mut [0; 3]).await.unwrap();
                stream.write_all(&[5, 0]).await.unwrap();
            };
            let (_tx, mut cancel) = watch::channel(0);
            let (ready, _) = tokio::join!(process.reusable(port, &mut cancel), answer);
            assert!(ready.unwrap());
            assert!(process.process.try_wait().unwrap().is_none());
            // 监听仍在，但不再回答握手。调用方应能在本次启动中继续拉起新进程。
            assert!(!process.reusable(port, &mut cancel).await.unwrap());
            assert!(process.process.try_wait().unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn no_listener_is_not_a_handshake_timeout() {
        // 只绑定、不监听：并行测试启动的子进程会短暂继承刚关闭的监听，让端口看起来仍有人应答。
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let error = check_socks5(port).await.unwrap_err();
        assert!(error.contains("没有程序在监听"), "{error}");
    }

    #[test]
    fn builds_dns_query_for_tcp_probe() {
        let query = build_dns_query("www.baidu.com");
        // header(12) + qname(1+3 + 1+5 + 1+3 + 1 = 15) + qtype/qclass(4)
        assert_eq!(query.len(), 31);
        assert_eq!(query[0..2], [0x4c, 0x56]);
        assert_eq!(query[2..4], [0x01, 0x00]);
        assert_eq!(query[4..6], [0x00, 0x01]);
        assert_eq!(query[12], 3);
        assert_eq!(&query[13..16], b"www");
        assert_eq!(query[16], 5);
        assert_eq!(&query[17..22], b"baidu");
        assert_eq!(query[22], 3);
        assert_eq!(&query[23..26], b"com");
        assert_eq!(query[26], 0);
        assert_eq!(&query[27..31], [0x00, 0x01, 0x00, 0x01]);
    }

    #[test]
    fn auto_restart_policy_thresholds() {
        assert!(!should_auto_restart(2, "running", 0, false));
        assert!(!should_auto_restart(3, "stopped", 0, false));
        assert!(!should_auto_restart(3, "running", 0, true));
        assert!(!should_auto_restart(3, "running", 3, false));
        assert!(should_auto_restart(3, "running", 0, false));
        assert!(should_auto_restart(10, "running", 2, false));
    }

    #[test]
    fn escapes_toml_strings() {
        assert_eq!(escape_toml("a\\b\"c"), "a\\\\b\\\"c");
        assert_eq!(escape_toml("line\nbreak"), "line\\nbreak");
    }

    #[test]
    fn preserves_session_for_detection_changes_but_not_login_changes() {
        let previous = CampusVpnConfig::default();
        let mut next = previous.clone();
        next.auto_detect_campus = !next.auto_detect_campus;
        next.probe_targets.clear();
        next.keepalive_host = "127.0.0.1".into();
        next.keepalive_port = 45678;
        assert!(same_session_config(&previous, &next));
        next.username = "new-account".into();
        assert!(!same_session_config(&previous, &next));
        next = previous.clone();
        next.socks_port += 1;
        assert!(!same_session_config(&previous, &next));
    }

    #[test]
    fn login_diagnostics_preserve_reasons_without_credentials() {
        for line in [
            "password: private",
            "password = \"private\"",
            "session_id='private value'",
            "session=\"private\"",
        ] {
            assert!(!redact_sensitive_vpn_line(line).contains("private"));
        }
        let safe = safe_error("dial: i/o timeout password=abc session=def session_id=ghi https://foo:bar@example.test/secret");
        assert_eq!(
            safe,
            "dial: i/o timeout password=*** session=*** session_id=*** https://example.test/***"
        );
        let mut health = VpnHealth::default();
        let (_, event) =
            classify_vpn_line("MotionPro tunnel lost: connection refused", &mut health).unwrap();
        assert!(event.contains("connection refused"));
    }

    #[test]
    fn error_kinds_match_the_frontend_contract() {
        for (code, text, kind) in [
            ("reuseUnavailable", "timeout", "reuseUnavailable"),
            ("port", "bind", "portBusy"),
            ("vpnAuth", "wrong password", "signIn"),
            ("lifecycle", "连接已取消", "cancelled"),
            ("vpnAuth", "authentication timed out", "timeout"),
            ("vpnAuth", "dial tcp: i/o timeout", "network"),
            ("vpn", "连接程序已退出", "exited"),
            ("vpn", "missing file", "unknown"),
        ] {
            assert_eq!(
                serde_json::to_value(failure_kind(code, text)).unwrap(),
                kind
            );
        }
    }

    #[test]
    fn classifies_vpn_log_lines() {
        assert_eq!(
            vpn_log_level(
                "2026/10/27 12:52:44 SOCKS5: tcp -> 10.134.142.235:22 attempt 4 failed \
                 (context deadline exceeded), retrying"
            ),
            "warn"
        );
        assert_eq!(
            vpn_log_level(
                "KeepAlive: lookup www.baidu.com on 223.5.5.5:53: read udp \
                 10.230.33.220:43982: i/o timeout"
            ),
            "warn"
        );
        assert_eq!(
            vpn_log_level(
                "[SOCKS5] 2026/10/27 12:52:48 [E]: server: readfrom tcp \
                 127.0.0.1:11080->127.0.0.1:59245: read tcp 10.230.33.220:57625: \
                 connection reset by peer"
            ),
            "error"
        );
        assert_eq!(
            vpn_log_level("2026/10/27 16:00:00 Initial FDU-Connect failed: cannot login"),
            "error"
        );
        assert_eq!(
            vpn_log_level(
                "2026/10/27 12:52:35 SOCKS5: tcp -> 10.134.142.145:22 still connecting \
                 after 2s, replying and waiting up to 20s"
            ),
            "info"
        );
        assert_eq!(vpn_log_level("KeepAlive: OK"), "info");
        assert_eq!(
            vpn_log_level("SOCKS5 server listening on 127.0.0.1:11080"),
            "info"
        );
    }

    #[test]
    fn builds_config_toml_with_credentials() {
        let forwarding = CampusPortForward {
            protocol: PortForwardProtocol::Tcp,
            bind_address: " 127.0.0.1:9898 ".into(),
            remote_address: " 192.0.2.10:22 ".into(),
        };
        let config = CampusVpnConfig {
            protocol: CampusVpnProtocol::EasyConnect,
            username: "user".into(),
            custom_proxy_domains: vec!["app.school.test".into()],
            port_forwarding: Some(forwarding.clone()),
            ..Default::default()
        };
        let forwards = [
            (None, 11081),
            (
                Some(ManagedForward::new(&forwarding, 11080).unwrap()),
                11080,
            ),
        ];
        for (forward, socks_port) in forwards {
            let toml = build_config_toml(
                &config,
                "p@ss\"word",
                None,
                "198.51.100.2",
                socks_port,
                forward,
                Some("en0"),
            );
            let parsed: toml::Table = toml.parse().unwrap();
            assert_eq!(parsed["username"].as_str(), Some("user"));
            assert_eq!(parsed["password"].as_str(), Some("p@ss\"word"));
            assert_eq!(parsed["server_address"].as_str(), Some("198.51.100.2"));
            assert_eq!(
                parsed["socks_bind"].as_str().unwrap(),
                format!("127.0.0.1:{socks_port}")
            );
            assert_eq!(parsed["dial_direct_proxy"].as_str(), Some(""));
            assert_eq!(parsed["proxy_all"].as_bool(), Some(true));
            assert_eq!(parsed["bind_interface"].as_str(), Some("en0"));
            assert_eq!(parsed["auto_detect_interface"].as_bool(), Some(true));
            assert_eq!(parsed["tun_mode"].as_bool(), Some(false));
            assert_eq!(parsed["add_route"].as_bool(), Some(false));
            assert_eq!(parsed["dns_hijack"].as_bool(), Some(false));
            assert_eq!(parsed["fake_ip"].as_bool(), Some(false));
            assert_eq!(parsed["tcp_tunnel_mode"].as_bool(), Some(false));
            assert_eq!(parsed["disable_keep_alive"].as_bool(), Some(true));
            assert_eq!(
                parsed["remote_dns_server"].as_str(),
                Some(defaults::CAMPUS_DNS)
            );
            assert_eq!(parsed["secondary_dns_server"].as_str(), Some("auto"));
            for obsolete in [
                "disable_fdu_dns",
                "socks_connect_timeout",
                "socks_early_reply_ms",
                "fdu_dns_server",
            ] {
                assert!(
                    !parsed.contains_key(obsolete),
                    "obsolete key {obsolete} must not be emitted"
                );
            }
            assert!(parsed["custom_dns"].as_array().unwrap().is_empty());
            assert_eq!(
                parsed["custom_proxy_domain"].as_array().unwrap()[0].as_str(),
                Some("app.school.test")
            );
            let entries = parsed["port_forwarding"].as_array().unwrap();
            assert_eq!(entries.len(), usize::from(forward.is_some()));
            if let Some(entry) = entries.first().and_then(toml::Value::as_table) {
                assert_eq!(entry["network_type"].as_str(), Some("tcp"));
                assert_eq!(entry["bind_address"].as_str(), Some("127.0.0.1:9898"));
                assert_eq!(entry["remote_address"].as_str(), Some("192.0.2.10:22"));
                assert_eq!(entry.len(), 3);
            }
        }
    }

    #[test]
    fn forward_readiness_uses_the_configured_protocol_and_listener() {
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut forward = ManagedForward {
            protocol: PortForwardProtocol::Udp,
            bind: udp.local_addr().unwrap(),
            remote: "192.0.2.10:22".parse().unwrap(),
        };
        let marker = [format!(
            "2026/11/22 12:00:00 UDP port forwarding: {} -> {}",
            forward.bind, forward.remote
        )];
        assert!(!forward.listener_ready(&[]));
        assert!(forward.listener_ready(&marker));
        assert_eq!(
            forward.probe_bind().unwrap_err().kind(),
            std::io::ErrorKind::AddrInUse
        );
        drop(udp);
        // 其他测试启动的子进程会在执行前短暂继承这个端口，等它真正释放再判断。
        let eventually = |condition: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if condition() {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(eventually(&|| !forward.listener_ready(&marker)));
        assert!(eventually(&|| forward.probe_bind().is_ok()));

        forward.protocol = PortForwardProtocol::Tcp;
        assert!(!forward.listener_ready(&marker));
        let marker = [format!(
            "TCP port forwarding: {} -> {}",
            forward.bind, forward.remote
        )];
        assert!(forward.listener_ready(&marker));
    }

    #[test]
    fn atrust_keeps_gateway_domain_and_uses_browser_auth() {
        let config = CampusVpnConfig {
            username: "existing-user".into(),
            proxy_all: true,
            ..Default::default()
        };
        let parsed: toml::Table = build_config_toml(
            &config,
            "existing-password",
            None,
            defaults::ATRUST_SERVER,
            11080,
            None,
            None,
        )
        .parse()
        .unwrap();
        assert_eq!(parsed["protocol"].as_str(), Some("atrust"));
        assert_eq!(
            parsed["server_address"].as_str(),
            Some(defaults::ATRUST_SERVER)
        );
        assert_eq!(parsed["auth_type"].as_str(), Some("labvpn/browser"));
        assert_eq!(parsed["password"].as_str(), Some(""));
        assert_eq!(parsed["username"].as_str(), Some(""));
        assert_eq!(parsed["client_data_file"].as_str(), Some(""));
        assert_eq!(parsed["proxy_all"].as_bool(), Some(false));
        assert_eq!(parsed["bind_interface"].as_str(), Some(""));
        assert_eq!(parsed["auto_detect_interface"].as_bool(), Some(true));
        assert_eq!(parsed["disable_keep_alive"].as_bool(), Some(false));
        assert_eq!(parsed["remote_dns_server"].as_str(), Some("auto"));
        assert_eq!(parsed["secondary_dns_server"].as_str(), Some("auto"));
        assert_eq!(parsed["tun_mode"].as_bool(), Some(false));
        assert_eq!(parsed["fake_ip"].as_bool(), Some(false));
        for obsolete in [
            "disable_fdu_dns",
            "socks_connect_timeout",
            "socks_early_reply_ms",
            "fdu_dns_server",
        ] {
            assert!(!parsed.contains_key(obsolete));
        }
    }

    fn motionpro_config() -> CampusVpnConfig {
        CampusVpnConfig {
            protocol: CampusVpnProtocol::MotionPro,
            server: defaults::TONGJI_VPN_SERVER.into(),
            username: "2150000".into(),
            ..Default::default()
        }
    }

    #[test]
    fn motionpro_submits_the_account_and_keeps_the_gateway_name() {
        let config = CampusVpnConfig {
            custom_proxy_domains: vec!["lab.example.net".into()],
            login_domain: "Radius".into(),
            // EasyConnect 的开关，这里不显示；交给校内 VPN 的流量始终走隧道。
            proxy_all: false,
            ..motionpro_config()
        };
        let parsed: toml::Table = build_config_toml(
            &config,
            "p@ss\"word",
            Some("JBSWY3DPEHPK3PXP"),
            defaults::TONGJI_VPN_SERVER,
            11080,
            None,
            Some("en0"),
        )
        .parse()
        .unwrap();
        for (key, expected) in [
            ("protocol", "motionpro"),
            ("username", "2150000"),
            ("password", "p@ss\"word"),
            ("server_address", "vpn.tongji.cn"),
            ("local_dns_server", defaults::GATEWAY_PUBLIC_DNS),
            ("remote_dns_server", "auto"),
            ("secondary_dns_server", "auto"),
            ("bind_interface", "en0"),
            ("auth_type", ""),
            // 网关不用动态口令，不必把密钥写进临时文件。
            ("totp_secret", ""),
        ] {
            assert_eq!(parsed[key].as_str(), Some(expected), "{key}");
        }
        for (key, expected) in [
            ("proxy_all", true),
            ("disable_fdu_config", true),
            ("disable_keep_alive", false),
            ("tun_mode", false),
        ] {
            assert_eq!(parsed[key].as_bool(), Some(expected), "{key}");
        }
        assert_eq!(
            parsed["custom_proxy_domain"][0].as_str(),
            Some("lab.example.net")
        );
    }

    #[tokio::test]
    async fn bridged_gateways_are_dialed_by_name() {
        let config = CampusVpnConfig {
            server: " vpn.tongji.cn ".into(),
            server_ip_override: Some("192.0.2.1".into()),
            ..motionpro_config()
        };
        assert_eq!(resolve_server_address(&config).await, "vpn.tongji.cn");
    }

    #[test]
    fn motionpro_reconnects_are_reported_as_tunnel_events() {
        let mut health = VpnHealth::default();
        let (level, event) = classify_vpn_line(
            "2026/12/25 22:00:00 MotionPro tunnel lost, reconnecting: EOF",
            &mut health,
        )
        .expect("lost");
        assert_eq!(level, "warn");
        assert!(event.contains("隧道中断"), "{event}");
        // 后续的重试失败不重复记录中断。
        assert!(classify_vpn_line(
            "MotionPro reconnect failed, next attempt in 1s: EOF",
            &mut health
        )
        .is_none());
        let (level, event) =
            classify_vpn_line("MotionPro tunnel restored", &mut health).expect("restored");
        assert_eq!(level, "info");
        assert!(event.contains("隧道恢复"), "{event}");
        assert_eq!(health.tunnel_reset, 1);
        assert!(health.tunnel_down_since.is_none());
    }

    async fn endings_of(
        protocol: CampusVpnProtocol,
        lines: &[&str],
    ) -> (Option<Ending>, Vec<String>) {
        let buffer: VpnLines = Arc::default();
        let health = std::sync::Mutex::default();
        let slot = std::sync::Mutex::new(None);
        for line in lines {
            record_vpn_line(line, &buffer, None, &health, protocol, None, &slot).await;
        }
        let recorded = buffer.lock().await.clone();
        (slot.into_inner().unwrap(), recorded)
    }

    #[tokio::test]
    async fn the_reason_for_ending_is_kept_for_the_user() {
        let (ending, lines) = endings_of(
            CampusVpnProtocol::MotionPro,
            &[
                "2026/12/25 22:00:00 VPN protocol: motionpro",
                "2026/12/25 22:00:01 VPN client setup error: gateway rejected the login (status 301, /prx/000/http/localhost/login)",
                "2026/12/25 22:00:01 trailing output",
            ],
        )
        .await;
        let ending = ending.expect("ending");
        assert_eq!(ending.next, NextStep::WaitForUser);
        assert!(lines.contains(&ending.message), "{lines:?}");
        assert_eq!(lines.len(), 3);

        let (ending, _) = endings_of(
            CampusVpnProtocol::MotionPro,
            &["2026/12/25 22:00:00 MotionPro signed out"],
        )
        .await;
        assert_eq!(ending, None);
    }

    #[test]
    fn a_changed_account_or_password_is_a_different_sign_in() {
        let config = motionpro_config();
        let account = account_fingerprint(&config, "old");
        assert_eq!(account_fingerprint(&config, "old"), account);
        assert_ne!(account_fingerprint(&config, "new"), account);
        let other = CampusVpnConfig {
            username: "2150001".into(),
            ..config.clone()
        };
        assert_ne!(account_fingerprint(&other, "old"), account);
        // 与登录无关的设置不改变结果，否则改一次分流就会重新提交密码。
        let unrelated = CampusVpnConfig {
            socks_port: 11999,
            custom_proxy_domains: vec!["lab.example.net".into()],
            ..config
        };
        assert_eq!(account_fingerprint(&unrelated, "old"), account);
    }

    #[test]
    fn a_test_never_signs_out_the_session_in_use_without_need() {
        let config = motionpro_config();
        let sign_in =
            |config: &CampusVpnConfig, password: &str| account_fingerprint(config, password);
        let live = (&config, sign_in(&config, "old"));
        // MotionPro 账号通常只能在线一处，账号密码没变就不必重新登录。
        assert_eq!(
            live_session(live, (&config, sign_in(&config, "old"))),
            LiveSession::SameSignIn
        );
        assert_eq!(
            live_session(live, (&config, sign_in(&config, "new"))),
            LiveSession::SameAccount
        );
        let mut other = config.clone();
        other.username = "2150001".into();
        assert_eq!(
            live_session(live, (&other, sign_in(&other, "old"))),
            LiveSession::Separate
        );
        other = config.clone();
        other.server = "vpn.example.edu".into();
        assert_eq!(
            live_session(live, (&other, sign_in(&other, "old"))),
            LiveSession::Separate
        );
        // EasyConnect 与 aTrust 沿用原来的行为：另外登录一次。
        let fudan = CampusVpnConfig::default();
        assert_eq!(
            live_session((&fudan, 1), (&fudan, 1)),
            LiveSession::Separate
        );
    }

    #[cfg(unix)]
    fn shell(script: &str) -> ManagedProcess {
        shell_with(script, Arc::default())
    }

    #[cfg(unix)]
    fn shell_with(script: &str, exited: Arc<Notify>) -> ManagedProcess {
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let (prompts, _) = mpsc::channel(1);
        let mut process = ManagedProcess::new(
            PathBuf::from("/bin/sh"),
            child,
            None,
            None,
            None,
            false,
            prompts,
            CampusVpnProtocol::MotionPro,
            exited,
        );
        process.sign_out = input;
        process
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_motionpro_lets_it_sign_out_first() {
        let mut process = shell("cat > /dev/null; echo signed out");
        process.stop().await.unwrap();
        process.drain().await;
        assert_eq!(process.recent(10).await, ["signed out"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_client_that_ends_on_its_own_is_reported_at_once() {
        let exited = Arc::<Notify>::default();
        let _process = shell_with("exit 2", Arc::clone(&exited));
        tokio::time::timeout(Duration::from_secs(5), exited.notified())
            .await
            .expect("the exit was not reported");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_client_that_does_not_sign_out_is_stopped_anyway() {
        let mut process = shell("exec sleep 30");
        let started = Instant::now();
        process.stop().await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(6));
        assert!(process.process.try_wait().unwrap().is_some());
    }

    #[test]
    fn writes_proxy_all_toggle() {
        let config = CampusVpnConfig {
            protocol: CampusVpnProtocol::EasyConnect,
            proxy_all: false,
            ..Default::default()
        };
        let toml = build_config_toml(
            &config,
            "pw",
            None,
            "stuvpn.fudan.edu.cn",
            11080,
            None,
            None,
        );
        assert!(toml.contains("proxy_all = false"));

        let config = CampusVpnConfig {
            protocol: CampusVpnProtocol::EasyConnect,
            proxy_all: true,
            ..Default::default()
        };
        let toml = build_config_toml(
            &config,
            "pw",
            None,
            "stuvpn.fudan.edu.cn",
            11080,
            None,
            None,
        );
        assert!(toml.contains("proxy_all = true"));

        let atrust = CampusVpnConfig {
            protocol: CampusVpnProtocol::ATrust,
            proxy_all: true,
            ..Default::default()
        };
        let toml = build_config_toml(&atrust, "", None, "vpn.fudan.edu.cn", 11080, None, None);
        assert!(toml.contains("proxy_all = false"));
    }

    #[test]
    fn redacts_sensitive_vpn_lines_and_preserves_event_markers() {
        let twfid = redact_sensitive_vpn_line("2026/10/27 10:16:47 Update TWFID: secret-12345");
        assert_eq!(twfid, "2026/10/27 10:16:47 Update TWFID: ***");
        assert!(twfid.contains("Update TWFID"));

        let token = redact_sensitive_vpn_line("2026/10/27 10:16:47 Token: deadbeefcafe");
        assert_eq!(token, "2026/10/27 10:16:47 Token: ***");

        let sid = redact_sensitive_vpn_line("2026/10/27 10:16:47 Server session ID: sess-xyz");
        assert_eq!(sid, "2026/10/27 10:16:47 Server session ID: ***");
        assert!(sid.contains("Server session ID:"));

        let url = redact_sensitive_vpn_line(
            "failed GET https://vpn.fudan.edu.cn/passport/v1/auth/cas?ticket=ST-secret&sid=abc",
        );
        assert_eq!(
            url,
            "failed GET https://vpn.fudan.edu.cn/passport/v1/auth/cas?***"
        );

        let sess = redact_sensitive_vpn_line("LABVPN_SESSION eyJhIjoxfQ==");
        assert_eq!(sess, "LABVPN_SESSION ***");
    }

    #[test]
    fn gateway_routes_are_read_but_never_logged() {
        let line = r#"{"domains":[".tongji.edu.cn"],"cidrs":["10.0.0.0/8"]}"#;
        let routes = parse_routes(line).expect("routes");
        assert_eq!(routes.domains, [".tongji.edu.cn"]);
        assert_eq!(routes.cidrs, ["10.0.0.0/8"]);
        assert!(parse_routes("not json").is_none());
        assert!(parse_routes(&format!(
            r#"{{"domains":["{}"]}}"#,
            "a".repeat(MAX_ROUTES_LINE)
        ))
        .is_none());

        assert_eq!(
            redact_sensitive_vpn_line(&format!("LABVPN_ROUTES {line}")),
            "LABVPN_ROUTES ***"
        );
    }

    #[test]
    fn known_gateways_are_resolved_outside_the_system_resolver() {
        for (server, expected) in [
            ("vpn.fudan.edu.cn", defaults::GATEWAY_PUBLIC_DNS),
            ("vpn2.tongji.edu.cn", defaults::GATEWAY_PUBLIC_DNS),
            ("vpn.example.test", ""),
        ] {
            let config = CampusVpnConfig {
                server: server.into(),
                ..Default::default()
            };
            let parsed: toml::Table =
                build_config_toml(&config, "", None, server, 11080, None, None)
                    .parse()
                    .unwrap();
            assert_eq!(parsed["local_dns_server"].as_str(), Some(expected));
            assert_eq!(parsed["server_address"].as_str(), Some(server));
        }
    }

    #[tokio::test]
    async fn the_fudan_resolver_is_not_a_health_check_for_other_schools() {
        let config = CampusVpnConfig {
            server: "vpn2.tongji.edu.cn".into(),
            ..Default::default()
        };
        assert!(campus_dns_target(&config).is_none());
        assert_eq!(
            campus_dns_target(&CampusVpnConfig::default()).as_deref(),
            Some(defaults::CAMPUS_DNS)
        );
    }

    #[test]
    fn session_key_matches_contract_format() {
        let config = CampusVpnConfig {
            server: " VPN.FUDAN.EDU.CN ".into(),
            port: 443,
            login_domain: " Radius ".into(),
            ..CampusVpnConfig::default()
        };
        assert_eq!(
            session_key(&config),
            "campus_vpn.atrust:vpn.fudan.edu.cn:443:Radius"
        );
    }

    #[tokio::test]
    async fn cleanup_stale_vpn_removes_leftover_configs_and_stale_pid() {
        let dir = std::env::temp_dir().join(format!("labvpn-vpn-cleanup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let toml = dir.join("config-123.toml");
        std::fs::write(&toml, "password = \"secret\"").unwrap();
        let pid = dir.join("fdu-connect.pid");
        std::fs::write(&pid, "99999999\n").unwrap();
        cleanup_stale_vpn(&dir, None).await.unwrap();
        assert!(!toml.exists());
        assert!(!pid.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
