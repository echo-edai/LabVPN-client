//! 跨平台 socket 工具：可绑定物理网卡的 TCP/UDP 探测。
//!
//! 为什么需要绑卡：用户机器上可能同时运行第三方 TUN（如 Shadowrocket / Clash TUN），
//! 它会抢占默认路由，导致普通探测无法判断"是否在校内"。绑定物理网卡后可绕过 TUN。

use std::io::ErrorKind;
#[cfg(any(windows, test))]
use std::net::Ipv4Addr;
use std::net::{IpAddr, SocketAddr};
#[cfg(unix)]
use std::num::NonZeroU32;
#[cfg(unix)]
use std::process::Command;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use crate::config::ProbeProtocol;
use crate::probe::ProbeAttempt;

/// 解析主机/端口为 socket 地址（字面 IP 不触发 DNS）。
pub fn resolve(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    if let Ok(ip) = host.trim().parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    use std::net::ToSocketAddrs;
    let addrs: Vec<SocketAddr> = (host.trim(), port).to_socket_addrs()?.collect();
    if addrs.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "域名解析失败",
        ));
    }
    Ok(addrs)
}

/// 一次 probe 的目标描述。
#[derive(Debug, Clone, Copy)]
pub struct IfaceRef<'a> {
    /// 网卡名
    pub name: &'a str,
    /// 系统网卡索引（用于绑定）
    pub index: Option<u32>,
    /// Windows 下用于绑定探测源的 IPv4 地址
    pub ip: Option<IpAddr>,
}

/// 按协议执行一次探测。
pub fn probe(target: &crate::config::ProbeTarget, iface: Option<IfaceRef<'_>>) -> ProbeAttempt {
    let timeout = Duration::from_millis(target.timeout_ms.max(100));
    match target.protocol {
        ProbeProtocol::Tcp => tcp_connect(&target.host, target.port, timeout, iface),
        ProbeProtocol::UdpDns => dns_query(&target.host, target.port, timeout, iface),
        ProbeProtocol::Icmp => ping(&target.host, timeout, iface),
    }
}

/// ICMP Ping 探测。
///
/// Windows 使用 IP Helper API 指定 IPv4 源地址，macOS/Linux 继续调用系统 `ping`。
pub fn ping(host: &str, timeout: Duration, iface: Option<IfaceRef<'_>>) -> ProbeAttempt {
    let target = host.trim();
    if target.is_empty() {
        return ProbeAttempt::failed("Ping 目标为空");
    }
    let addrs = match resolve(target, 0) {
        Ok(addrs) => addrs,
        Err(err) => return ProbeAttempt::failed(format!("解析失败：{err}")),
    };
    if let Some(attempt) = reject_fake_ip_target(target, &addrs) {
        return attempt;
    }

    ping_platform(target, &addrs, timeout, iface)
}

#[cfg(windows)]
fn ping_platform(
    _host: &str,
    addrs: &[SocketAddr],
    timeout: Duration,
    iface: Option<IfaceRef<'_>>,
) -> ProbeAttempt {
    let Some(target) = addrs.iter().find_map(|addr| match addr.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }) else {
        return ProbeAttempt::failed("Ping 目标不是 IPv4 地址，未执行探测");
    };
    ping_windows(target, timeout, iface)
}

#[cfg(unix)]
fn ping_platform(
    host: &str,
    _addrs: &[SocketAddr],
    timeout: Duration,
    iface: Option<IfaceRef<'_>>,
) -> ProbeAttempt {
    #[cfg(target_os = "macos")]
    let timeout_ms = timeout.as_millis().max(100).to_string();
    #[cfg(not(target_os = "macos"))]
    let timeout_secs = timeout.as_secs().max(1).to_string();

    let mut command;
    #[cfg(target_os = "macos")]
    {
        command = Command::new("/sbin/ping");
        command.args(["-c", "1", "-n", "-W", timeout_ms.as_str()]);
        if let Some(iface) = iface {
            command.args(["-b", iface.name]);
        }
        command.arg(host);
    }
    #[cfg(not(target_os = "macos"))]
    {
        command = Command::new("ping");
        command.args(["-c", "1", "-n", "-W", timeout_secs.as_str()]);
        if let Some(iface) = iface {
            command.args(["-I", iface.name]);
        }
        command.arg(host);
    }

    let start = Instant::now();
    match command.output() {
        Ok(output) if output.status.success() => {
            let elapsed = start.elapsed().as_millis() as u64;
            ProbeAttempt {
                ok: true,
                elapsed_ms: elapsed,
                bound: iface.is_some(),
                detail: if let Some(iface) = iface {
                    format!("ICMP 可达 {}ms（已绑定 {}）", elapsed, iface.name)
                } else {
                    format!("ICMP 可达 {elapsed}ms")
                },
            }
        }
        Ok(output) => {
            let elapsed = start.elapsed().as_millis() as u64;
            let code = output
                .status
                .code()
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string());
            let bound = ping_failure_bound(output.status.code(), iface.is_some());
            ProbeAttempt {
                ok: false,
                elapsed_ms: elapsed,
                bound,
                detail: format!("ICMP 不可达（ping 退出码 {code}）"),
            }
        }
        Err(err) => ProbeAttempt::failed(format!("执行 ping 失败：{err}")),
    }
}

#[cfg(not(any(unix, windows)))]
fn ping_platform(
    _host: &str,
    _addrs: &[SocketAddr],
    _timeout: Duration,
    _iface: Option<IfaceRef<'_>>,
) -> ProbeAttempt {
    ProbeAttempt::failed("当前平台不支持 ICMP 探测")
}

#[cfg(windows)]
fn ping_windows(target: Ipv4Addr, timeout: Duration, iface: Option<IfaceRef<'_>>) -> ProbeAttempt {
    use core::ffi::c_void;
    use std::mem::{align_of, size_of};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2Ex, ICMP_ECHO_REPLY,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    struct IcmpHandle(*mut c_void);

    impl Drop for IcmpHandle {
        fn drop(&mut self) {
            // SAFETY: 句柄来自 IcmpCreateFile，且只在此处关闭一次。
            unsafe {
                IcmpCloseHandle(self.0);
            }
        }
    }

    // SAFETY: IcmpCreateFile 无参数，返回值由下面的 INVALID_HANDLE_VALUE 检查。
    let handle = unsafe { IcmpCreateFile() };
    if handle == INVALID_HANDLE_VALUE {
        // SAFETY: GetLastError 读取当前线程最近一次 Win32 调用的错误码。
        let error = unsafe { GetLastError() };
        return ProbeAttempt::failed(format!("创建 ICMP 句柄失败（错误码 {error}）"));
    }
    let _handle = IcmpHandle(handle);

    let request_data = b"LabVPN";
    let required_size =
        size_of::<ICMP_ECHO_REPLY>() + request_data.len() + 8 + size_of::<IO_STATUS_BLOCK>();
    let word_count = required_size.div_ceil(align_of::<u64>());
    let mut reply_buffer = vec![0u64; word_count];
    let source = iface
        .and_then(|value| value.ip)
        .and_then(|ip| match ip {
            IpAddr::V4(ip) => Some(u32::from_ne_bytes(ip.octets())),
            IpAddr::V6(_) => None,
        })
        .unwrap_or(0);
    let destination = u32::from_ne_bytes(target.octets());
    let timeout_ms = timeout.as_millis().clamp(1, u32::MAX as u128) as u32;
    let start = Instant::now();
    // SAFETY: 句柄有效，源/目标地址是 IPv4 网络序，所有缓冲区在调用期间保持有效且对齐。
    // ReplyBuffer 按文档包含 ICMP_ECHO_REPLY、请求数据、8 字节错误信息和 IO_STATUS_BLOCK。
    let reply_count = unsafe {
        IcmpSendEcho2Ex(
            _handle.0,
            null_mut(),
            None,
            null(),
            source,
            destination,
            request_data.as_ptr().cast::<c_void>(),
            request_data.len() as u16,
            null(),
            reply_buffer.as_mut_ptr().cast::<c_void>(),
            (reply_buffer.len() * size_of::<u64>()) as u32,
            timeout_ms,
        )
    };
    let elapsed = start.elapsed().as_millis() as u64;
    if reply_count == 0 {
        // SAFETY: GetLastError 读取同步 IcmpSendEcho2Ex 调用的错误码。
        let error = unsafe { GetLastError() };
        return classify_icmp_reply(error, None, destination, source, elapsed);
    }

    // SAFETY: Windows 已报告至少一个回包，缓冲区首地址按 u64 对齐，且空间不小于回复结构。
    let reply = unsafe { &*reply_buffer.as_ptr().cast::<ICMP_ECHO_REPLY>() };
    classify_icmp_reply(
        reply.Status,
        Some(reply.Address),
        destination,
        source,
        elapsed,
    )
}

#[cfg(unix)]
fn ping_failure_bound(code: Option<i32>, iface_bound: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        iface_bound && code == Some(2)
    }
    #[cfg(not(target_os = "macos"))]
    {
        iface_bound && code == Some(1)
    }
}

fn reject_fake_ip_target(host: &str, addrs: &[SocketAddr]) -> Option<ProbeAttempt> {
    if host.trim().parse::<IpAddr>().is_err() && addrs.iter().any(|addr| is_fake_ip(addr.ip())) {
        Some(ProbeAttempt::failed(
            "域名解析到 TUN Fake-IP，未执行探测（无法判断校园网状态）",
        ))
    } else {
        None
    }
}

fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)
        }
        IpAddr::V6(_) => false,
    }
}

#[cfg(any(windows, test))]
fn classify_icmp_reply(
    status: u32,
    reply_address: Option<u32>,
    destination: u32,
    source_address: u32,
    elapsed_ms: u64,
) -> ProbeAttempt {
    let ok = status == ICMP_STATUS_SUCCESS && reply_address == Some(destination);
    let bound = match reply_address {
        None => status == ICMP_STATUS_TIMEOUT && source_address != 0,
        Some(address) if status == ICMP_STATUS_SUCCESS => {
            source_address != 0
                && address != 0
                && (address != source_address || address == destination)
        }
        Some(address) => {
            source_address != 0
                && address != 0
                && address != source_address
                && !is_local_icmp_status(status)
        }
    };
    let detail = match reply_address {
        Some(_) if ok => {
            if bound {
                format!("ICMP 可达 {elapsed_ms}ms（已绑定物理网卡）")
            } else {
                format!("ICMP 可达 {elapsed_ms}ms")
            }
        }
        Some(address) if status == ICMP_STATUS_SUCCESS => format!(
            "ICMP 回包地址不符（收到 {}，目标 {}）",
            format_ipv4(address),
            format_ipv4(destination)
        ),
        Some(_) if status == ICMP_STATUS_TIMEOUT => "ICMP 超时（请求已发出）".to_string(),
        Some(_) if is_local_icmp_status(status) => {
            format!("ICMP 本地错误（状态码 {status}）")
        }
        Some(_) => format!("ICMP 回包状态 {status}（请求已发出）"),
        None if status == ICMP_STATUS_TIMEOUT => "ICMP 超时（请求已发出）".to_string(),
        None => format!("ICMP 未收到回包（错误码 {status}）"),
    };
    ProbeAttempt {
        ok,
        elapsed_ms,
        bound,
        detail,
    }
}

#[cfg(any(windows, test))]
const ICMP_STATUS_SUCCESS: u32 = 0;
#[cfg(any(windows, test))]
const ICMP_STATUS_DEST_NET_UNREACHABLE: u32 = 11002;
#[cfg(any(windows, test))]
const ICMP_STATUS_DEST_HOST_UNREACHABLE: u32 = 11003;
#[cfg(any(windows, test))]
const ICMP_STATUS_DEST_PROT_UNREACHABLE: u32 = 11004;
#[cfg(any(windows, test))]
const ICMP_STATUS_DEST_PORT_UNREACHABLE: u32 = 11005;
#[cfg(any(windows, test))]
const ICMP_STATUS_NO_RESOURCES: u32 = 11006;
#[cfg(any(windows, test))]
const ICMP_STATUS_TIMEOUT: u32 = 11010;
#[cfg(any(windows, test))]
const ICMP_STATUS_BAD_REQ: u32 = 11011;
#[cfg(any(windows, test))]
const ICMP_STATUS_BAD_ROUTE: u32 = 11012;
#[cfg(any(windows, test))]
const ICMP_STATUS_TTL_EXPIRED_TRANSIT: u32 = 11013;
#[cfg(any(windows, test))]
const ICMP_STATUS_GENERAL_FAILURE: u32 = 11050;
#[cfg(any(windows, test))]
const ICMP_STATUS_MIN: u32 = 11001;
#[cfg(any(windows, test))]
const ICMP_STATUS_MAX: u32 = 11050;

#[cfg(any(windows, test))]
fn is_local_icmp_status(status: u32) -> bool {
    if matches!(
        status,
        ICMP_STATUS_DEST_NET_UNREACHABLE
            | ICMP_STATUS_DEST_HOST_UNREACHABLE
            | ICMP_STATUS_DEST_PROT_UNREACHABLE
            | ICMP_STATUS_DEST_PORT_UNREACHABLE
            | ICMP_STATUS_TTL_EXPIRED_TRANSIT
    ) {
        return false;
    }
    matches!(
        status,
        ICMP_STATUS_GENERAL_FAILURE
            | ICMP_STATUS_BAD_REQ
            | ICMP_STATUS_BAD_ROUTE
            | ICMP_STATUS_NO_RESOURCES
    ) || !(ICMP_STATUS_MIN..=ICMP_STATUS_MAX).contains(&status)
}

#[cfg(any(windows, test))]
fn format_ipv4(address: u32) -> Ipv4Addr {
    Ipv4Addr::from(address.to_ne_bytes())
}

/// TCP 连接探测（可绑定网卡）。
pub fn tcp_connect(
    host: &str,
    port: u16,
    timeout: Duration,
    iface: Option<IfaceRef<'_>>,
) -> ProbeAttempt {
    let addrs = match resolve(host, port) {
        Ok(addrs) => addrs,
        Err(err) => return ProbeAttempt::failed(format!("解析失败：{err}")),
    };
    if let Some(attempt) = reject_fake_ip_target(host, &addrs) {
        return attempt;
    }
    let addr = addrs[0];
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = match Socket::new(domain, Type::STREAM, Some(Protocol::TCP)) {
        Ok(socket) => socket,
        Err(err) => return ProbeAttempt::failed(format!("创建 socket 失败：{err}")),
    };

    let mut bound = false;
    if let Some(iface) = iface {
        bound = bind_to_interface(&socket, domain, iface);
    }

    let start = Instant::now();
    let result = socket.connect_timeout(&SockAddr::from(addr), timeout);
    let elapsed = start.elapsed().as_millis() as u64;
    match result {
        Ok(()) => ProbeAttempt {
            ok: true,
            elapsed_ms: elapsed,
            bound,
            detail: if bound {
                format!(
                    "{}ms（已绑定 {}）",
                    elapsed,
                    iface.map(|i| i.name).unwrap_or("-")
                )
            } else {
                format!("{elapsed}ms")
            },
        },
        Err(err) => ProbeAttempt {
            ok: false,
            elapsed_ms: elapsed,
            bound: bound && !is_network_path_error(&err),
            detail: format!("{}ms（{err}）", elapsed),
        },
    }
}

/// UDP DNS 探测：向 DNS 服务器查询一个公网域名的 A 记录。
pub fn dns_query(
    host: &str,
    port: u16,
    timeout: Duration,
    iface: Option<IfaceRef<'_>>,
) -> ProbeAttempt {
    let addrs = match resolve(host, port) {
        Ok(addrs) => addrs,
        Err(err) => return ProbeAttempt::failed(format!("解析失败：{err}")),
    };
    if let Some(attempt) = reject_fake_ip_target(host, &addrs) {
        return attempt;
    }
    let addr = addrs[0];
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = match Socket::new(domain, Type::DGRAM, Some(Protocol::UDP)) {
        Ok(socket) => socket,
        Err(err) => return ProbeAttempt::failed(format!("创建 socket 失败：{err}")),
    };
    let mut bound = false;
    if let Some(iface) = iface {
        bound = bind_to_interface(&socket, domain, iface);
    }
    if !bound {
        let bind_addr = if addr.is_ipv4() {
            SocketAddr::from(([0, 0, 0, 0], 0))
        } else {
            SocketAddr::from(([0u16; 8], 0))
        };
        if let Err(err) = socket.bind(&SockAddr::from(bind_addr)) {
            return ProbeAttempt::failed(format!("绑定失败：{err}"));
        }
    }
    if let Err(err) = socket.connect(&SockAddr::from(addr)) {
        return ProbeAttempt {
            ok: false,
            elapsed_ms: 0,
            bound: bound && !is_network_path_error(&err),
            detail: format!("连接失败：{err}"),
        };
    }
    if let Err(err) = socket.set_read_timeout(Some(timeout)) {
        return ProbeAttempt::failed(format!("设置超时失败：{err}"));
    }
    // 转为 std UdpSocket 使用稳定 API
    let udp_socket = std::net::UdpSocket::from(socket);

    let query = build_dns_query("www.fudan.edu.cn", rand_id());
    let start = Instant::now();
    if let Err(err) = udp_socket.send(&query) {
        return ProbeAttempt {
            ok: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
            bound: bound && !is_network_path_error(&err),
            detail: format!("发送失败：{err}"),
        };
    }
    let mut buf = [0u8; 512];
    match udp_socket.recv(&mut buf) {
        Ok(size) => {
            let elapsed = start.elapsed().as_millis() as u64;
            match parse_dns_response(&buf[..size]) {
                Some(response) if response.answer_count > 0 => ProbeAttempt {
                    ok: true,
                    elapsed_ms: elapsed,
                    bound,
                    detail: format!("{}ms（DNS 应答）", elapsed),
                },
                Some(_) => ProbeAttempt {
                    ok: false,
                    elapsed_ms: elapsed,
                    bound,
                    detail: "DNS 无应答记录".to_string(),
                },
                None => ProbeAttempt {
                    ok: false,
                    elapsed_ms: elapsed,
                    bound,
                    detail: "DNS 响应非法".to_string(),
                },
            }
        }
        Err(err) => {
            let elapsed = start.elapsed().as_millis() as u64;
            ProbeAttempt {
                ok: false,
                elapsed_ms: elapsed,
                bound: bound && !is_network_path_error(&err),
                detail: format!("{}ms（{err}）", elapsed),
            }
        }
    }
}

fn is_network_path_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown | ErrorKind::AddrNotAvailable
    )
}

/// 把 socket 绑定到指定界面；返回是否成功。
fn bind_to_interface(socket: &Socket, domain: Domain, iface: IfaceRef<'_>) -> bool {
    #[cfg(unix)]
    {
        let Some(index) = iface.index.and_then(NonZeroU32::new) else {
            return false;
        };
        match domain {
            Domain::IPV4 => socket.bind_device_by_index_v4(Some(index)).is_ok(),
            Domain::IPV6 => socket.bind_device_by_index_v6(Some(index)).is_ok(),
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        // 绑定本地 IPv4 地址，让 Windows 选择对应的物理网卡。
        let Some(IpAddr::V4(ip)) = iface.ip else {
            return false;
        };
        if domain != Domain::IPV4 {
            return false;
        }
        socket
            .bind(&SockAddr::from(SocketAddr::new(IpAddr::V4(ip), 0)))
            .is_ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn rand_id() -> u16 {
    // 用时间戳低 16 位做事务 ID 足够（探测场景不要求密码学随机）
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| (duration.subsec_nanos() & 0xffff) as u16)
        .unwrap_or(0x1a2b)
}

/// 构造一个 A 记录 DNS 查询包。
pub fn build_dns_query(name: &str, id: u16) -> Vec<u8> {
    let mut packet = Vec::with_capacity(64);
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&0x0100u16.to_be_bytes()); // RD=1
    packet.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
    packet.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    packet.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    packet.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
    for label in name.trim_end_matches('.').split('.') {
        let len = label.len().min(63);
        packet.push(len as u8);
        packet.extend_from_slice(&label.as_bytes()[..len]);
    }
    packet.push(0);
    packet.extend_from_slice(&1u16.to_be_bytes()); // QTYPE=A
    packet.extend_from_slice(&1u16.to_be_bytes()); // QCLASS=IN
    packet
}

/// DNS 响应摘要。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DnsResponse {
    /// 事务 ID
    pub id: u16,
    /// 返回码（0=NOERROR）
    pub rcode: u8,
    /// 应答记录数
    pub answer_count: u16,
}

/// 解析 DNS 响应头（只取诊断需要的字段）。
pub fn parse_dns_response(packet: &[u8]) -> Option<DnsResponse> {
    if packet.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([packet[0], packet[1]]);
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    let rcode = (flags & 0x000f) as u8;
    let answer_count = u16::from_be_bytes([packet[6], packet[7]]);
    Some(DnsResponse {
        id,
        rcode,
        answer_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_dns_query() {
        let query = build_dns_query("www.fudan.edu.cn", 0x1234);
        assert_eq!(query[0..2], [0x12, 0x34]);
        assert_eq!(u16::from_be_bytes([query[4], query[5]]), 1);
        // 以 0 结尾 + QTYPE/QCLASS
        assert!(query.ends_with(&[0, 0, 1, 0, 1]));
    }

    #[test]
    fn parses_dns_response() {
        let mut packet = vec![0u8; 12];
        packet[0] = 0x12;
        packet[1] = 0x34;
        packet[3] = 0x80; // QR=1
        packet[6] = 0;
        packet[7] = 3; // 3 answers
        let parsed = parse_dns_response(&packet).expect("parse");
        assert_eq!(parsed.id, 0x1234);
        assert_eq!(parsed.answer_count, 3);
        assert_eq!(parsed.rcode, 0);
        assert!(parse_dns_response(&[0u8; 4]).is_none());
    }

    #[test]
    fn classifies_icmp_reply_status_and_address() {
        let target = u32::from_ne_bytes([100, 64, 189, 45]);
        let other = u32::from_ne_bytes([100, 64, 189, 1]);
        let source = u32::from_ne_bytes([192, 168, 1, 20]);

        let success = classify_icmp_reply(ICMP_STATUS_SUCCESS, Some(target), target, source, 3);
        assert!(success.ok);
        assert!(success.bound);

        let timeout = classify_icmp_reply(ICMP_STATUS_TIMEOUT, None, target, source, 100);
        assert!(!timeout.ok);
        assert!(timeout.bound);

        let ttl_expired = classify_icmp_reply(
            ICMP_STATUS_TTL_EXPIRED_TRANSIT,
            Some(other),
            target,
            source,
            4,
        );
        assert!(!ttl_expired.ok);
        assert!(ttl_expired.bound);

        let unreachable = classify_icmp_reply(
            ICMP_STATUS_DEST_HOST_UNREACHABLE,
            Some(other),
            target,
            source,
            4,
        );
        assert!(!unreachable.ok);
        assert!(unreachable.bound);

        let wrong_address =
            classify_icmp_reply(ICMP_STATUS_SUCCESS, Some(other), target, source, 4);
        assert!(!wrong_address.ok);
        assert!(wrong_address.bound);

        let unbound_success = classify_icmp_reply(ICMP_STATUS_SUCCESS, Some(target), target, 0, 3);
        assert!(unbound_success.ok);
        assert!(!unbound_success.bound);
    }

    #[test]
    fn local_icmp_failure_is_not_bound() {
        let target = u32::from_ne_bytes([100, 64, 189, 45]);
        let source = u32::from_ne_bytes([192, 168, 1, 20]);
        let attempt =
            classify_icmp_reply(ICMP_STATUS_GENERAL_FAILURE, Some(source), target, source, 0);
        assert!(!attempt.ok);
        assert!(!attempt.bound);

        let router_network_unreachable = classify_icmp_reply(
            ICMP_STATUS_DEST_NET_UNREACHABLE,
            Some(u32::from_ne_bytes([192, 168, 1, 1])),
            target,
            source,
            0,
        );
        assert!(!router_network_unreachable.ok);
        assert!(router_network_unreachable.bound);

        let local_network_unreachable = classify_icmp_reply(
            ICMP_STATUS_DEST_NET_UNREACHABLE,
            Some(source),
            target,
            source,
            0,
        );
        assert!(!local_network_unreachable.ok);
        assert!(!local_network_unreachable.bound);

        let local_host_unreachable = classify_icmp_reply(
            ICMP_STATUS_DEST_HOST_UNREACHABLE,
            Some(source),
            target,
            source,
            0,
        );
        assert!(!local_host_unreachable.ok);
        assert!(!local_host_unreachable.bound);
    }

    #[test]
    fn no_reply_error_codes_are_unreliable_except_timeout() {
        let target = u32::from_ne_bytes([100, 64, 189, 45]);
        let source = u32::from_ne_bytes([192, 168, 1, 20]);
        for error in [ICMP_STATUS_DEST_HOST_UNREACHABLE, 87, 1231] {
            let attempt = classify_icmp_reply(error, None, target, source, 0);
            assert!(!attempt.ok, "error={error}");
            assert!(!attempt.bound, "error={error}");
        }
        let timeout = classify_icmp_reply(ICMP_STATUS_TIMEOUT, None, target, source, 0);
        assert!(!timeout.ok);
        assert!(timeout.bound);
    }

    #[test]
    fn domain_fake_ip_is_rejected_before_probe() {
        let attempt = reject_fake_ip_target(
            "campus.example",
            &[SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(198, 18, 0, 42)),
                0,
            )],
        )
        .expect("fake-ip should be rejected");
        assert!(!attempt.ok);
        assert!(!attempt.bound);
    }

    #[cfg(windows)]
    #[test]
    fn windows_loopback_icmp_uses_the_source_address() {
        let iface = IfaceRef {
            name: "Loopback Pseudo-Interface 1",
            index: Some(1),
            ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        };
        let attempt = ping("127.0.0.1", Duration::from_secs(1), Some(iface));
        assert!(attempt.ok, "{attempt:?}");
        assert!(attempt.bound, "{attempt:?}");
    }
}
