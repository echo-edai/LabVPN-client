//! 校园网多信号探测。
//!
//! 信号来源（按可信度）：
//! 1. **ICMP Ping 校内网关**（默认 10.134.140.1）：ping 通即 **100% 在校内**，
//!    自动跳过 fdu-connect 并让校内流量全部直连
//! 2. 本地物理网卡 IP 是否命中校内网段（强信号）
//! 3. 内网 TCP / UDP DNS 探针是否可达（强信号，且**绑定物理网卡**以绕过第三方 TUN）
//! 4. Wi-Fi SSID 是否为复旦校园网（辅助信号）
//!
//! 输出带置信度的 [`CampusStatus`]，供 UI 展示每个信号的结果，并支持手动覆盖。

pub mod socket;
pub mod tracker;

pub use tracker::{CampusTracker, Observation};

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::campus::School;
use crate::config::{CampusVpnConfig, ProbeTarget};
use crate::util;

/// 单次探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAttempt {
    /// 是否成功
    pub ok: bool,
    /// 耗时（毫秒）
    pub elapsed_ms: u64,
    /// 是否成功绑定网卡
    pub bound: bool,
    /// 细节（展示给用户）
    pub detail: String,
}

impl ProbeAttempt {
    /// 构造失败结果。
    pub fn failed(detail: impl Into<String>) -> Self {
        Self {
            ok: false,
            elapsed_ms: 0,
            bound: false,
            detail: detail.into(),
        }
    }
}

/// 本机网卡信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceInfo {
    /// 网卡名
    pub name: String,
    /// 系统网卡索引
    pub index: Option<u32>,
    /// IP 地址
    pub ip: Option<IpAddr>,
    /// 前缀长度
    pub prefix: Option<u8>,
    /// 是否虚拟网卡（TUN/TAP/回环/桥接等）
    pub is_virtual: bool,
}

impl InterfaceInfo {
    /// 计算 CIDR 表示，如 `192.168.1.0/24`。
    pub fn cidr(&self) -> Option<String> {
        let ip = self.ip?;
        let prefix = self.prefix?;
        match ip {
            IpAddr::V4(v4) => {
                let raw = u32::from(v4);
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix as u32)
                };
                Some(format!(
                    "{}/{}",
                    std::net::Ipv4Addr::from(raw & mask),
                    prefix
                ))
            }
            IpAddr::V6(v6) => {
                let raw = u128::from(v6);
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix as u32)
                };
                Some(format!(
                    "{}/{}",
                    std::net::Ipv6Addr::from(raw & mask),
                    prefix
                ))
            }
        }
    }
}

/// 采集本机所有网卡信息。
pub fn collect_interfaces() -> Vec<InterfaceInfo> {
    let mut result = Vec::new();
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return result;
    };
    for iface in ifaces {
        let (ip, prefix) = match iface.addr {
            if_addrs::IfAddr::V4(addr) => (Some(IpAddr::V4(addr.ip)), Some(addr.prefixlen)),
            if_addrs::IfAddr::V6(addr) => (Some(IpAddr::V6(addr.ip)), Some(addr.prefixlen)),
        };
        let is_virtual = ip
            .map(|ip| is_virtual_interface(&iface.name, ip))
            .unwrap_or(true);
        result.push(InterfaceInfo {
            name: iface.name,
            index: iface.index,
            ip,
            prefix,
            is_virtual,
        });
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    result
}

/// 判断虚拟网卡（TUN/TAP/回环/桥接/容器等）。
pub fn is_virtual_interface(name: &str, ip: IpAddr) -> bool {
    let lower = name.to_ascii_lowercase();
    const VIRTUAL_PREFIXES: &[&str] = &[
        "utun",
        "tun",
        "tap",
        "ppp",
        "ipsec",
        "wg",
        "wintun",
        "meta",
        "tailscale",
        "zerotier",
        "lo",
        "loopback",
        "bridge",
        "br-",
        "docker",
        "veth",
        "virbr",
        "vmnet",
        "awdl",
        "llw",
        "gif",
        "stf",
        "anpi",
        "clash",
        "mihomo",
        "singbox",
        "sing-box",
        "shadowrocket",
        "vpn",
    ];
    if name == "lo0" || name == "lo" {
        return true;
    }
    if VIRTUAL_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    // Fake-IP 网段（第三方代理 TUN 常见）
    if let IpAddr::V4(v4) = ip {
        let octets = v4.octets();
        if octets[0] == 198 && (octets[1] == 18 || octets[1] == 19) {
            return true;
        }
        if v4.is_loopback() {
            return true;
        }
    }
    false
}

/// 判断是否存在活跃的虚拟 TUN/VPN 网卡（不含普通回环或容器桥接网卡）。
pub fn has_active_tun_interface(ifaces: &[InterfaceInfo]) -> bool {
    const TUN_PREFIXES: &[&str] = &[
        "utun",
        "tun",
        "tap",
        "wintun",
        "mihomo",
        "meta",
        "clash",
        "singbox",
        "sing-box",
        "tailscale",
        "zerotier",
        "wg",
        "wireguard",
        "ppp",
        "ipsec",
        "shadowrocket",
        "vpn",
        "fdu",
        "sangfor",
        "atrust",
        "easyconnect",
    ];
    ifaces.iter().any(|iface| {
        let Some(ip) = iface.ip else {
            return false;
        };
        if ip.is_loopback() {
            return false;
        }
        let lower = iface.name.to_ascii_lowercase();
        if let IpAddr::V4(v4) = ip {
            let octets = v4.octets();
            if octets[0] == 198 && (octets[1] == 18 || octets[1] == 19) {
                return true;
            }
        }
        TUN_PREFIXES.iter().any(|prefix| lower.starts_with(prefix))
    })
}

/// 挑选主用物理网卡：优先非虚拟、IPv4 非环回/链路本地。
pub fn pick_primary_interface(ifaces: &[InterfaceInfo]) -> Option<&InterfaceInfo> {
    ifaces
        .iter()
        .filter(|iface| !iface.is_virtual)
        .filter(|iface| match iface.ip {
            Some(IpAddr::V4(v4)) => !v4.is_loopback() && !v4.is_link_local(),
            Some(IpAddr::V6(_)) => false,
            None => false,
        })
        .max_by_key(|iface| iface.prefix.unwrap_or(0) as u32)
}

/// 出口物理网卡：跟随系统默认路由；默认路由在 TUN 上或查不到时按 [`pick_primary_interface`] 挑选。
pub fn outbound_interface(
    ifaces: &[InterfaceInfo],
    route_ip: Option<IpAddr>,
) -> Option<&InterfaceInfo> {
    ifaces
        .iter()
        .find(|iface| !iface.is_virtual && iface.ip.is_some() && iface.ip == route_ip)
        .or_else(|| pick_primary_interface(ifaces))
}

/// 系统默认路由使用的本机地址；UDP `connect` 只查路由表，不发送数据。
pub fn default_route_ip() -> Option<IpAddr> {
    route_ip(Ipv4Addr::new(223, 5, 5, 5))
}

fn route_ip(destination: Ipv4Addr) -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((destination, 53)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// 本机直连子网（仅 IPv4，非虚拟网卡），用于生成 `DIRECT` 规则。
pub fn local_subnets(ifaces: &[InterfaceInfo]) -> Vec<String> {
    let mut subnets: Vec<String> = ifaces
        .iter()
        .filter(|iface| !iface.is_virtual)
        .filter_map(InterfaceInfo::cidr)
        .filter(|cidr| cidr.contains('.'))
        .collect();
    subnets.sort();
    subnets.dedup();
    subnets
}

/// 信号类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalKind {
    /// 本地 IP 段
    IpRange,
    /// TCP 探针
    TcpProbe,
    /// UDP DNS 探针
    DnsProbe,
    /// ICMP Ping 探针
    PingProbe,
    /// Wi-Fi SSID
    Wifi,
    /// 手动覆盖
    Manual,
}

/// 单个信号结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalResult {
    /// 信号类型
    pub kind: SignalKind,
    /// 信号名称（UI 展示）
    pub name: String,
    /// 是否命中
    pub ok: bool,
    /// 权重
    pub weight: u8,
    /// 本次结论是否可以用来改变校园网状态
    #[serde(default)]
    pub reliable: bool,
    /// 细节
    pub detail: String,
}

/// 校园网检测结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampusStatus {
    /// 是否在校园网
    pub on_campus: bool,
    /// 置信度 0.0 - 1.0
    pub confidence: f32,
    /// 本次整体结论是否可以用来改变校园网状态
    #[serde(default)]
    pub reliable: bool,
    /// 各信号明细
    pub signals: Vec<SignalResult>,
    /// 检测时间
    pub checked_at: DateTime<Utc>,
    /// 使用的物理网卡
    pub interface: Option<String>,
    /// 手动覆盖值（None 表示自动检测）
    pub manual_override: Option<bool>,
}

impl CampusStatus {
    /// 应用手动覆盖（用户强制"在校内/在校外"）。
    pub fn apply_manual_override(mut self, override_value: Option<bool>) -> Self {
        self.manual_override = override_value;
        if let Some(value) = override_value {
            self.on_campus = value;
            self.confidence = 1.0;
            self.reliable = true;
            self.signals.push(SignalResult {
                kind: SignalKind::Manual,
                name: "手动设置".to_string(),
                ok: value,
                weight: 255,
                reliable: true,
                detail: if value {
                    "用户强制指定为校内".to_string()
                } else {
                    "用户强制指定为校外".to_string()
                },
            });
        }
        self
    }

    /// 一行摘要，用于日志与 UI 提示。
    pub fn summary(&self) -> String {
        if self.on_campus {
            format!("校内网络（置信度 {:.0}%）", self.confidence * 100.0)
        } else {
            format!("校外网络（置信度 {:.0}%）", (1.0 - self.confidence) * 100.0)
        }
    }
}

/// 探测输入。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProbeInput {
    /// 探测目标
    pub targets: Vec<ProbeTarget>,
    /// 校内 IP 段
    pub campus_cidrs: Vec<String>,
    /// 指定物理网卡（None 则自动挑选）
    pub interface: Option<String>,
    /// Wi-Fi SSID（可选，由平台层采集）
    pub ssid: Option<String>,
}

impl ProbeInput {
    /// 按校内 VPN 配置组装探测输入，不采用其他学校的内置信号。
    pub fn for_campus(
        vpn: &CampusVpnConfig,
        interface: Option<String>,
        ssid: Option<String>,
    ) -> Self {
        Self {
            targets: vpn.active_probe_targets(),
            campus_cidrs: vpn.active_campus_cidrs(),
            interface,
            // 目前只认识复旦的无线网名称。
            ssid: ssid.filter(|_| vpn.school() != School::Tongji),
        }
    }
}

/// 探测执行器（便于测试注入 mock）。
pub trait ProbeRunner {
    /// 执行一次探测。
    fn probe(&self, target: &ProbeTarget, iface: Option<socket::IfaceRef<'_>>) -> ProbeAttempt;
}

/// 系统真实探测执行器。
pub struct SystemProbeRunner;

impl ProbeRunner for SystemProbeRunner {
    fn probe(&self, target: &ProbeTarget, iface: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
        socket::probe(target, iface)
    }
}

/// 采集本机接口并执行自动检测。
pub fn detect(input: &ProbeInput) -> CampusStatus {
    let ifaces = collect_interfaces();
    detect_with(&SystemProbeRunner, &ifaces, input)
}

/// 使用指定网卡信息与执行器做检测（纯函数，便于测试）。
pub fn detect_with(
    runner: &dyn ProbeRunner,
    ifaces: &[InterfaceInfo],
    input: &ProbeInput,
) -> CampusStatus {
    detect_with_platform(runner, ifaces, input, cfg!(windows))
}

fn detect_with_platform(
    runner: &dyn ProbeRunner,
    ifaces: &[InterfaceInfo],
    input: &ProbeInput,
    allow_unbound_without_tun: bool,
) -> CampusStatus {
    let tun_active = has_active_tun_interface(ifaces);
    let primary = input
        .interface
        .as_deref()
        .and_then(|name| preferred_interface_by_name(ifaces, name))
        .or_else(|| pick_primary_interface(ifaces));

    let mut signals = Vec::new();

    // 1) 本地 IP 段
    if !input.campus_cidrs.is_empty() {
        let mut matched = Vec::new();
        for iface in ifaces.iter().filter(|iface| !iface.is_virtual) {
            let Some(ip) = iface.ip else { continue };
            for cidr in &input.campus_cidrs {
                if ip_in_cidr(ip, cidr) {
                    matched.push(format!("{ip}（{}）命中 {cidr}", iface.name));
                }
            }
        }
        signals.push(SignalResult {
            kind: SignalKind::IpRange,
            name: "本地 IP 段".to_string(),
            ok: !matched.is_empty(),
            weight: 80,
            reliable: !matched.is_empty() || has_reliable_physical_ipv4(ifaces),
            detail: if matched.is_empty() {
                "本机 IP 不属于校内网段".to_string()
            } else {
                matched.join("；")
            },
        });
    }

    // 2) 网络探针
    for target in &input.targets {
        let port_required = !matches!(target.protocol, crate::config::ProbeProtocol::Icmp);
        if target.host.trim().is_empty() || (port_required && target.port == 0) {
            continue;
        }
        let iface_ref = primary.map(|iface| socket::IfaceRef {
            name: iface.name.as_str(),
            index: iface.index,
            ip: iface.ip,
        });
        let attempt = if iface_ref.is_some() {
            runner.probe(target, iface_ref)
        } else {
            ProbeAttempt::failed("未找到物理网卡，未执行探测")
        };
        let (kind, name) = match target.protocol {
            crate::config::ProbeProtocol::Tcp => {
                (SignalKind::TcpProbe, format!("TCP {}", target.name))
            }
            crate::config::ProbeProtocol::UdpDns => {
                (SignalKind::DnsProbe, format!("DNS {}", target.name))
            }
            crate::config::ProbeProtocol::Icmp => {
                (SignalKind::PingProbe, format!("Ping {}", target.name))
            }
        };
        let bind_note = if let Some(iface) = primary {
            if attempt.bound {
                format!("已绑定 {}", iface.name)
            } else {
                format!("未绑定 {}", iface.name)
            }
        } else {
            "未找到物理网卡".to_string()
        };
        // 隧道可达不代表身处校内，未成功绑卡的结果通常仅供诊断；
        // Windows 没有活跃 TUN 时，允许采用默认物理路径探测结果。
        let usable = attempt.ok && (attempt.bound || (allow_unbound_without_tun && !tun_active));
        let detail = if attempt.ok && !usable {
            format!("{}；未验证物理路径，不参与校内判定", attempt.detail)
        } else if attempt.detail.contains("已绑定") || primary.is_none() {
            attempt.detail
        } else if attempt.ok && usable && !attempt.bound {
            format!("{}（未检测到虚拟 TUN，按默认路径判定）", attempt.detail)
        } else {
            format!("{}；{}", attempt.detail, bind_note)
        };
        signals.push(SignalResult {
            kind,
            name,
            ok: usable,
            weight: target.weight.min(100),
            reliable: usable || attempt.bound,
            detail,
        });
    }

    // 3) Wi-Fi SSID
    if let Some(ssid) = &input.ssid {
        let lower = ssid.to_ascii_lowercase();
        let ok = lower.contains("fdu") || lower.contains("fudan");
        signals.push(SignalResult {
            kind: SignalKind::Wifi,
            name: "Wi-Fi SSID".to_string(),
            ok,
            weight: if ok { 70 } else { 20 },
            reliable: ok,
            detail: if ok {
                format!("已连接复旦校园网：{ssid}")
            } else {
                format!("当前 SSID：{ssid}")
            },
        });
    }

    let (on_campus, confidence) = score(&signals);

    CampusStatus {
        on_campus,
        confidence,
        reliable: campus_status_reliability(&signals, on_campus),
        signals,
        checked_at: Utc::now(),
        interface: primary.map(|iface| iface.name.clone()),
        manual_override: None,
    }
}

fn has_reliable_physical_ipv4(ifaces: &[InterfaceInfo]) -> bool {
    ifaces.iter().any(|iface| {
        if iface.is_virtual {
            return false;
        }
        let Some(IpAddr::V4(ip)) = iface.ip else {
            return false;
        };
        !ip.is_loopback() && !ip.is_link_local()
    })
}

fn preferred_interface_by_name<'a>(
    ifaces: &'a [InterfaceInfo],
    name: &str,
) -> Option<&'a InterfaceInfo> {
    ifaces
        .iter()
        .find(|iface| {
            iface.name == name
                && !iface.is_virtual
                && matches!(
                    iface.ip,
                    Some(IpAddr::V4(ip)) if !ip.is_loopback() && !ip.is_link_local()
                )
        })
        .or_else(|| {
            ifaces
                .iter()
                .find(|iface| iface.name == name && !iface.is_virtual)
        })
}

/// 根据信号判断本次校园网状态是否可以用于切换。
fn campus_status_reliability(signals: &[SignalResult], on_campus: bool) -> bool {
    if on_campus {
        signals.iter().any(|signal| signal.ok && signal.reliable)
    } else {
        signals.iter().any(|signal| signal.kind != SignalKind::Wifi)
            && signals
                .iter()
                .filter(|signal| signal.kind != SignalKind::Wifi)
                .all(|signal| signal.reliable)
    }
}

fn score(signals: &[SignalResult]) -> (bool, f32) {
    if signals.is_empty() {
        return (false, 0.0);
    }
    // 校内网关 ping 通 ⇒ 确定性处于校园内网：100% 置信度，直接跳过 VPN、校内流量全直连
    if signals
        .iter()
        .any(|signal| signal.ok && signal.kind == SignalKind::PingProbe)
    {
        return (true, 1.0);
    }
    let total: u32 = signals.iter().map(|signal| u32::from(signal.weight)).sum();
    let positive: u32 = signals
        .iter()
        .filter(|signal| signal.ok)
        .map(|signal| u32::from(signal.weight))
        .sum();
    let ratio = if total == 0 {
        0.0
    } else {
        positive as f32 / total as f32
    };
    // 强信号：本地 IP 段命中 / 复旦 SSID / 高权重内网探针成功
    let local_evidence = signals
        .iter()
        .any(|signal| signal.ok && matches!(signal.kind, SignalKind::IpRange | SignalKind::Wifi));
    let probe_evidence = signals
        .iter()
        .any(|signal| signal.ok && signal.weight >= 90);
    let strong = local_evidence || probe_evidence;
    let on_campus = strong || ratio >= 0.5;
    let confidence = if on_campus {
        if strong {
            // 已有确定性证据（校内 IP/复旦 SSID/可达的校园内网探针），
            // 即使其余信号失败（如经 NAT 路由器上网、魔改 TUN 干扰）也保持高置信度。
            ratio.clamp(0.9, 1.0)
        } else {
            ratio.clamp(0.6, 0.89)
        }
    } else {
        ratio.min(0.5)
    };
    (on_campus, confidence)
}

/// 判断 IP 是否落在 CIDR 内（v4/v6）。
pub fn ip_in_cidr(ip: IpAddr, cidr: &str) -> bool {
    match ip {
        IpAddr::V4(v4) => match util::parse_cidr_v4(cidr) {
            Some((net, prefix)) => {
                let mask = if prefix == 0 {
                    0u32
                } else {
                    u32::MAX << (32 - prefix as u32)
                };
                (u32::from(v4) & mask) == u32::from(net)
            }
            None => false,
        },
        IpAddr::V6(v6) => match util::parse_cidr_v6(cidr) {
            Some((net, prefix)) => {
                let mask = if prefix == 0 {
                    0u128
                } else {
                    u128::MAX << (128 - prefix as u32)
                };
                (u128::from(v6) & mask) == u128::from(net)
            }
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{default_campus_cidrs, default_probe_targets, ProbeProtocol};
    use std::cell::Cell;
    use std::collections::HashMap;

    struct MockRunner {
        answers: HashMap<String, bool>,
    }

    impl ProbeRunner for MockRunner {
        fn probe(
            &self,
            target: &ProbeTarget,
            _iface: Option<socket::IfaceRef<'_>>,
        ) -> ProbeAttempt {
            let ok = self.answers.get(&target.host).copied().unwrap_or(false);
            ProbeAttempt {
                ok,
                elapsed_ms: 5,
                bound: true,
                detail: if ok { "5ms".into() } else { "timeout".into() },
            }
        }
    }

    fn campus_iface() -> InterfaceInfo {
        InterfaceInfo::wifi(
            "en0",
            Some(12),
            Some(IpAddr::V4("10.188.1.10".parse().unwrap())),
            Some(19),
            false,
        )
    }

    impl InterfaceInfo {
        fn wifi(
            name: &str,
            index: Option<u32>,
            ip: Option<IpAddr>,
            prefix: Option<u8>,
            is_virtual: bool,
        ) -> Self {
            Self {
                name: name.to_string(),
                index,
                ip,
                prefix,
                is_virtual,
            }
        }
    }

    #[test]
    fn outbound_interface_follows_the_default_route() {
        let iface = |name: &str, ip: &str, prefix, is_virtual| {
            InterfaceInfo::wifi(
                name,
                None,
                Some(ip.parse().unwrap()),
                Some(prefix),
                is_virtual,
            )
        };
        // Windows 装有 VMware 时，虚拟网卡的 /24 比校园网的 /16 更长
        let ifaces = [
            iface("VMware Network Adapter VMnet8", "192.168.126.1", 24, false),
            iface("WLAN", "100.80.12.34", 16, false),
            iface("Meta", "198.18.0.1", 30, true),
        ];
        let name = |route_ip: Option<&str>| {
            outbound_interface(&ifaces, route_ip.map(|ip| ip.parse().unwrap()))
                .map(|iface| iface.name.as_str())
        };
        assert_eq!(name(Some("100.80.12.34")), Some("WLAN"));
        // 默认路由在第三方 TUN 上或查不到时，仍按原规则挑选物理网卡
        let fallback = pick_primary_interface(&ifaces).map(|iface| iface.name.as_str());
        assert_eq!(name(Some("198.18.0.1")), fallback);
        assert_eq!(name(None), fallback);
    }

    #[test]
    fn loopback_route_uses_local_address() {
        assert_eq!(
            route_ip(Ipv4Addr::LOCALHOST),
            Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
        );
    }

    #[test]
    fn detects_campus_by_ip_range() {
        let ifaces = vec![
            campus_iface(),
            InterfaceInfo::wifi(
                "utun11",
                Some(20),
                Some("198.18.0.1".parse().unwrap()),
                Some(24),
                true,
            ),
        ];
        let runner = MockRunner {
            answers: HashMap::new(),
        };
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let status = detect_with(&runner, &ifaces, &input);
        assert!(status.on_campus, "{:#?}", status.signals);
        assert_eq!(status.interface.as_deref(), Some("en0"));
        assert!(status.confidence >= 0.6);
    }

    #[test]
    fn detects_campus_by_probe_off_campus_ip() {
        let ifaces = vec![InterfaceInfo::wifi(
            "en0",
            Some(12),
            Some("192.168.1.10".parse().unwrap()),
            Some(24),
            false,
        )];
        let mut answers = HashMap::new();
        answers.insert("10.176.52.2".to_string(), true);
        let runner = MockRunner { answers };
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let status = detect_with(&runner, &ifaces, &input);
        assert!(status.on_campus);
        assert!(
            status.confidence >= 0.9,
            "校园内网探针可达应给出高置信度：{:#?}",
            status.signals
        );
        assert!(status
            .signals
            .iter()
            .any(|signal| signal.kind == SignalKind::TcpProbe && signal.ok));
    }

    #[test]
    fn one_weight_seventy_tcp_probe_does_not_make_default_targets_campus() {
        struct TcpDnsOnly;

        impl ProbeRunner for TcpDnsOnly {
            fn probe(&self, target: &ProbeTarget, _: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
                let ok = target.protocol == ProbeProtocol::Tcp
                    && target.host == "202.120.224.26"
                    && target.port == 53;
                ProbeAttempt {
                    ok,
                    elapsed_ms: 5,
                    bound: true,
                    detail: if ok { "5ms".into() } else { "timeout".into() },
                }
            }
        }

        let ifaces = vec![InterfaceInfo::wifi(
            "WLAN",
            Some(12),
            Some("192.168.1.10".parse().unwrap()),
            Some(24),
            false,
        )];
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let status = detect_with(&TcpDnsOnly, &ifaces, &input);
        assert!(!status.on_campus, "{:#?}", status.signals);
    }

    #[test]
    fn named_interface_prefers_a_usable_ipv4_entry() {
        struct CaptureInterface {
            ip: Cell<Option<IpAddr>>,
        }

        impl ProbeRunner for CaptureInterface {
            fn probe(&self, _: &ProbeTarget, iface: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
                self.ip.set(iface.and_then(|value| value.ip));
                ProbeAttempt::failed("测试探针")
            }
        }

        let ifaces = [
            InterfaceInfo::wifi(
                "WLAN",
                Some(12),
                Some("fe80::1234".parse().unwrap()),
                Some(64),
                false,
            ),
            InterfaceInfo::wifi(
                "WLAN",
                Some(12),
                Some("2001:da8:8001::1234".parse().unwrap()),
                Some(64),
                false,
            ),
            InterfaceInfo::wifi(
                "WLAN",
                Some(12),
                Some("100.64.0.10".parse().unwrap()),
                Some(15),
                false,
            ),
        ];
        let input = ProbeInput {
            targets: vec![ProbeTarget {
                name: "同济网关".into(),
                host: "100.64.0.1".into(),
                port: 0,
                protocol: ProbeProtocol::Icmp,
                weight: 100,
                timeout_ms: 1000,
            }],
            interface: Some("WLAN".into()),
            ..Default::default()
        };
        let runner = CaptureInterface {
            ip: Cell::new(None),
        };
        let _ = detect_with_platform(&runner, &ifaces, &input, false);
        assert_eq!(
            runner.ip.get(),
            Some(IpAddr::V4("100.64.0.10".parse().unwrap()))
        );
    }

    #[test]
    fn ping_campus_gateway_means_100_percent_campus() {
        // 经 NAT 路由器上网（本地 IP 非校内段），但能 ping 通校内网关 10.134.140.1
        let ifaces = vec![InterfaceInfo::wifi(
            "en0",
            Some(12),
            Some("192.168.1.10".parse().unwrap()),
            Some(24),
            false,
        )];
        let mut answers = HashMap::new();
        answers.insert("10.134.140.1".to_string(), true);
        let runner = MockRunner { answers };
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let status = detect_with(&runner, &ifaces, &input);
        assert!(status.on_campus);
        assert_eq!(status.confidence, 1.0);
        assert!(status
            .signals
            .iter()
            .any(|signal| signal.kind == SignalKind::PingProbe && signal.ok));
    }

    #[test]
    fn tunnel_default_does_not_make_school_route_direct() {
        struct TunnelOnlyProbe;

        impl ProbeRunner for TunnelOnlyProbe {
            fn probe(&self, _: &ProbeTarget, iface: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
                let iface = iface.expect("探针必须指定物理网卡");
                // 模拟隧道可达、物理绑卡失败后也能探测到同一个网关。
                ProbeAttempt {
                    ok: true,
                    elapsed_ms: 5,
                    bound: iface.name == "utun8",
                    detail: "探测可达".into(),
                }
            }
        }

        let interfaces = [
            InterfaceInfo::wifi("utun8", Some(8), "198.18.0.1".parse().ok(), Some(24), true),
            InterfaceInfo::wifi("en0", Some(12), "192.0.2.10".parse().ok(), Some(24), false),
        ];
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            interface: Some("utun8".into()),
            ..Default::default()
        };
        let status = detect_with(&TunnelOnlyProbe, &interfaces, &input);
        assert_eq!(status.interface.as_deref(), Some("en0"));
        assert!(!status.on_campus, "{:#?}", status.signals);
        assert!(status.signals.iter().any(|signal| {
            signal.kind == SignalKind::PingProbe && !signal.ok && signal.detail.contains("不参与")
        }));

        let tunnel_only = detect_with(&TunnelOnlyProbe, &interfaces[..1], &input);
        assert!(tunnel_only.interface.is_none());
        assert!(!tunnel_only.on_campus);
    }

    #[test]
    fn off_campus_when_nothing_matches() {
        let ifaces = vec![InterfaceInfo::wifi(
            "en0",
            Some(12),
            Some("192.168.1.10".parse().unwrap()),
            Some(24),
            false,
        )];
        let runner = MockRunner {
            answers: HashMap::new(),
        };
        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let status = detect_with(&runner, &ifaces, &input);
        assert!(!status.on_campus);
        assert!(status.confidence <= 0.5);
    }

    #[test]
    fn manual_override_wins() {
        let status = CampusStatus {
            on_campus: false,
            confidence: 0.0,
            reliable: false,
            signals: vec![],
            checked_at: Utc::now(),
            interface: None,
            manual_override: None,
        };
        let forced = status.clone().apply_manual_override(Some(true));
        assert!(forced.on_campus);
        assert_eq!(forced.confidence, 1.0);
        assert!(forced.reliable);
        assert!(forced.signals.iter().any(|s| s.kind == SignalKind::Manual));
    }

    #[test]
    fn computes_local_subnets() {
        let ifaces = vec![
            campus_iface(),
            InterfaceInfo::wifi(
                "en0",
                None,
                Some("10.188.1.10".parse().unwrap()),
                Some(19),
                false,
            ),
            InterfaceInfo::wifi(
                "utun11",
                None,
                Some("198.18.0.1".parse().unwrap()),
                Some(24),
                true,
            ),
        ];
        let subnets = local_subnets(&ifaces);
        assert_eq!(subnets, vec!["10.188.0.0/19"]);
    }

    #[test]
    fn wifi_ssid_signal() {
        let runner = MockRunner {
            answers: HashMap::new(),
        };
        let input = ProbeInput {
            targets: vec![],
            campus_cidrs: vec![],
            interface: None,
            ssid: Some("fduwireless".to_string()),
        };
        let status = detect_with(&runner, &[], &input);
        assert!(status.on_campus);
        let other = ProbeInput {
            ssid: Some("HomeWiFi".to_string()),
            ..Default::default()
        };
        let status = detect_with(&runner, &[], &other);
        assert!(!status.on_campus);
    }

    #[test]
    fn probe_input_keeps_every_signal_for_fudan() {
        let vpn = CampusVpnConfig::default();
        let input = ProbeInput::for_campus(&vpn, Some("en0".into()), Some("fduwireless".into()));
        assert_eq!(input.targets, vpn.probe_targets);
        assert_eq!(input.campus_cidrs, vpn.campus_cidrs);
        assert_eq!(input.interface.as_deref(), Some("en0"));
        assert_eq!(input.ssid.as_deref(), Some("fduwireless"));
    }

    #[test]
    fn probe_input_ignores_fudan_signals_for_tongji() {
        let mut vpn = CampusVpnConfig {
            server: "vpn2.tongji.edu.cn".into(),
            ..Default::default()
        };
        // 同济出口与复旦同在 202.120.0.0/16，沿用默认值会把同济校内误判为「已在校内」而跳过 VPN。
        let input = ProbeInput::for_campus(&vpn, None, Some("fduwireless".into()));
        assert!(input.targets.is_empty(), "{:?}", input.targets);
        assert!(input.campus_cidrs.is_empty(), "{:?}", input.campus_cidrs);
        assert!(input.ssid.is_none());

        // 用户自己填写的目标与网段继续生效，改过超时的复旦目标仍然忽略。
        vpn.probe_targets[0].timeout_ms = 500;
        let own = ProbeTarget {
            name: "own".into(),
            host: "192.0.2.10".into(),
            port: 443,
            ..vpn.probe_targets[1].clone()
        };
        vpn.probe_targets.push(own.clone());
        vpn.campus_cidrs.push("192.0.2.0/24".into());
        let input = ProbeInput::for_campus(&vpn, None, None);
        assert_eq!(input.targets, [own]);
        assert_eq!(input.campus_cidrs, ["192.0.2.0/24"]);
    }

    #[test]
    fn ip_in_cidr_works_for_both_families() {
        assert!(ip_in_cidr("10.188.1.10".parse().unwrap(), "10.188.0.0/16"));
        assert!(!ip_in_cidr("10.230.1.10".parse().unwrap(), "10.188.0.0/16"));
        assert!(ip_in_cidr(
            "2001:da8:8001:844::1".parse().unwrap(),
            "2001:da8:8001::/48"
        ));
    }

    #[test]
    fn proto_default_is_tcp() {
        assert_eq!(ProbeProtocol::default(), ProbeProtocol::Tcp);
    }

    #[test]
    fn campus_tracker_keeps_confirmed_campus_when_tunnel_probe_is_unbound() {
        struct PhysicalProbe {
            bound: bool,
        }

        impl ProbeRunner for PhysicalProbe {
            fn probe(&self, target: &ProbeTarget, _: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
                assert_eq!(target.host, "100.64.0.1");
                ProbeAttempt {
                    ok: true,
                    elapsed_ms: 5,
                    bound: self.bound,
                    detail: "ICMP 可达".to_string(),
                }
            }
        }

        let ifaces = [
            InterfaceInfo::wifi(
                "WLAN",
                Some(12),
                "100.64.0.10".parse().ok(),
                Some(15),
                false,
            ),
            InterfaceInfo::wifi("Meta", Some(20), "198.18.0.1".parse().ok(), Some(30), true),
        ];
        assert!(has_active_tun_interface(&ifaces));
        let input = ProbeInput {
            targets: vec![ProbeTarget {
                name: "同济网关".to_string(),
                host: "100.64.0.1".to_string(),
                port: 0,
                protocol: ProbeProtocol::Icmp,
                weight: 100,
                timeout_ms: 1000,
            }],
            campus_cidrs: Vec::new(),
            ..Default::default()
        };

        let bound = detect_with_platform(&PhysicalProbe { bound: true }, &ifaces, &input, true);
        assert!(bound.on_campus);
        assert!(bound.reliable);
        assert!(bound.signals[0].ok);
        assert!(bound.signals[0].reliable);

        let unbound = detect_with_platform(&PhysicalProbe { bound: false }, &ifaces, &input, true);
        assert!(!unbound.on_campus);
        assert!(!unbound.reliable);
        assert!(!unbound.signals[0].ok);
        assert!(!unbound.signals[0].reliable);

        let mut tracker = CampusTracker::default();
        let first = tracker.observe(bound);
        let held = tracker.observe(unbound);
        assert!(first.changed);
        assert!(!held.changed);
        assert!(held.status.on_campus);
        assert!(!held.status.reliable);
        assert_eq!(tracker.last(), Some(&held.status));
    }

    #[test]
    fn empty_signals_are_an_unreliable_off_campus_first_observation() {
        let mut tracker = CampusTracker::default();
        let observation = tracker.observe(CampusStatus {
            on_campus: false,
            confidence: 0.0,
            reliable: false,
            signals: Vec::new(),
            checked_at: Utc::now(),
            interface: None,
            manual_override: None,
        });
        assert!(observation.changed);
        assert!(!observation.status.on_campus);
        assert!(!observation.status.reliable);
    }

    #[test]
    fn campus_status_reliability_requires_a_reliable_positive_or_complete_negative_set() {
        let signal = |kind, ok, reliable| SignalResult {
            kind,
            name: "测试".to_string(),
            ok,
            weight: 50,
            reliable,
            detail: String::new(),
        };
        assert!(!campus_status_reliability(&[], false));
        assert!(campus_status_reliability(
            &[
                signal(SignalKind::TcpProbe, true, true),
                signal(SignalKind::Wifi, false, false),
            ],
            true,
        ));
        assert!(!campus_status_reliability(
            &[signal(SignalKind::TcpProbe, true, false)],
            true,
        ));
        assert!(campus_status_reliability(
            &[
                signal(SignalKind::TcpProbe, false, true),
                signal(SignalKind::DnsProbe, false, true),
            ],
            false,
        ));
        assert!(campus_status_reliability(
            &[signal(SignalKind::TcpProbe, true, true)],
            false,
        ));
        assert!(!campus_status_reliability(
            &[
                signal(SignalKind::TcpProbe, false, false),
                signal(SignalKind::DnsProbe, false, true),
            ],
            false,
        ));
        assert!(!campus_status_reliability(
            &[signal(SignalKind::Wifi, false, false)],
            false,
        ));
    }

    #[test]
    fn windows_unbound_probe_works_without_active_tun_and_rejects_when_tun_active() {
        struct UnboundProbe;
        impl ProbeRunner for UnboundProbe {
            fn probe(&self, target: &ProbeTarget, _: Option<socket::IfaceRef<'_>>) -> ProbeAttempt {
                let ok = target.host == "10.134.140.1";
                ProbeAttempt {
                    ok,
                    elapsed_ms: 4,
                    bound: false,
                    detail: if ok {
                        "ICMP 可达 4ms".into()
                    } else {
                        "timeout".into()
                    },
                }
            }
        }

        let input = ProbeInput {
            targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            ..Default::default()
        };
        let clean_windows = vec![
            InterfaceInfo::wifi(
                "以太网",
                Some(5),
                "192.168.1.20".parse().ok(),
                Some(24),
                false,
            ),
            InterfaceInfo::wifi(
                "Loopback Pseudo-Interface 1",
                Some(1),
                "127.0.0.1".parse().ok(),
                Some(8),
                true,
            ),
        ];
        assert!(!has_active_tun_interface(&clean_windows));
        let status = detect_with_platform(&UnboundProbe, &clean_windows, &input, true);
        assert!(status.on_campus, "{:#?}", status.signals);
        assert_eq!(status.confidence, 1.0);

        let with_tun = vec![
            InterfaceInfo::wifi(
                "以太网",
                Some(5),
                "192.168.1.20".parse().ok(),
                Some(24),
                false,
            ),
            InterfaceInfo::wifi("wintun", Some(9), "198.18.0.1".parse().ok(), Some(16), true),
        ];
        assert!(has_active_tun_interface(&with_tun));
        let status_tun = detect_with_platform(&UnboundProbe, &with_tun, &input, true);
        assert!(!status_tun.on_campus, "{:#?}", status_tun.signals);
    }
}
