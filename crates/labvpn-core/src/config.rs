//! 应用配置模型、默认值、校验与版本迁移。
//!
//! 设计原则：
//! - 全部 `camelCase` JSON，前后端一致；
//! - 敏感字段只存「引用」(SecretRef)，真实值由应用层密钥库保管；
//! - 每个结构体都实现 `Default` 并带 `#[serde(default)]`，便于向后兼容升级。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, SocketAddrV4};

use crate::campus::School;
use crate::error::{CoreError, CoreResult};
use crate::util;

/// 当前配置版本，结构变更时 +1 并在 [`AppConfig::migrate`] 中补迁移。
pub const CONFIG_VERSION: u32 = 4;

/// 默认参数（与 demand.md §9 保持一致）。
pub mod defaults {
    /// mihomo 混合代理端口
    pub const MIXED_PORT: u16 = 7897;
    /// mihomo REST 控制端口
    pub const CONTROLLER_PORT: u16 = 9097;
    /// fdu-connect SOCKS 端口（托管模式）
    pub const VPN_SOCKS_PORT: u16 = 11080;
    /// 复旦旧版 SSL VPN 服务器
    pub const VPN_SERVER: &str = "stuvpn.fudan.edu.cn";
    /// 复旦新版 aTrust VPN 服务器
    pub const ATRUST_SERVER: &str = "vpn.fudan.edu.cn";
    /// 复旦统一身份认证。
    pub const ATRUST_IDP: &str = "id.fudan.edu.cn";
    /// 复旦 UIS 登录入口。
    pub const FUDAN_UIS: &str = "uis.fudan.edu.cn";
    /// 同济 VPN 服务器（MotionPro）
    pub const TONGJI_VPN_SERVER: &str = "vpn.tongji.cn";
    /// 同济 aTrust 服务器，只接受另外开通过的账号
    pub const TONGJI_ATRUST_SERVER: &str = "vpn2.tongji.edu.cn";
    /// 同济统一身份认证。
    pub const TONGJI_IDP: &str = "iam.tongji.edu.cn";
    /// 解析已知公网网关时使用的直连解析器。
    pub const GATEWAY_PUBLIC_DNS: &str = "223.5.5.5";
    /// 校内 VPN 端口
    pub const VPN_PORT: u16 = 443;
    /// 复旦校内 DNS
    pub const CAMPUS_DNS: &str = "202.120.224.26";
    /// 订阅请求 UA（多数机场按 Clash UA 返回 YAML）
    pub const SUBSCRIPTION_UA: &str = "clash-verge/v2.4.2";
    /// 订阅默认更新周期（小时）
    pub const UPDATE_INTERVAL_HOURS: u32 = 12;
    /// 校园网探测默认超时（毫秒）
    pub const PROBE_TIMEOUT_MS: u64 = 1500;
    /// 校园网关 Ping 探测目标（ping 通即 100% 校内）
    pub const CAMPUS_PING_TARGET: &str = "10.134.140.1";
    /// Ping 探测默认超时（毫秒）
    pub const PING_TIMEOUT_MS: u64 = 2000;
    /// 节点测速 URL（自动选最低延迟时使用）
    pub const NODE_TEST_URL: &str = "http://www.gstatic.com/generate_204";
    /// 节点自动测速间隔（秒）
    pub const NODE_TEST_INTERVAL_SECS: u64 = 300;
    /// 节点切换容差（毫秒）
    pub const NODE_TOLERANCE_MS: u64 = 50;
}

/// 密钥库中使用的键名常量。配置里只保存这些键。
pub mod secret_keys {
    /// 校内 VPN 密码
    pub const CAMPUS_PASSWORD: &str = "campus_vpn.password";
    /// 校内 VPN TOTP Secret
    pub const CAMPUS_TOTP: &str = "campus_vpn.totp_secret";
    /// SSH 密码
    pub const SSH_PASSWORD: &str = "ssh.password";
    /// SSH 私钥口令
    pub const SSH_KEY_PASSPHRASE: &str = "ssh.key_passphrase";
    /// mihomo 控制端口 secret
    pub const CONTROLLER_SECRET: &str = "engine.controller_secret";
}

/// 密钥引用：密钥库中的键名。
pub type SecretRef = String;

/// 订阅流量信息（来自 `subscription-userinfo` 响应头）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrafficInfo {
    /// 已上传字节
    pub upload: u64,
    /// 已下载字节
    pub download: u64,
    /// 总流量字节（0 表示未知/不限）
    pub total: u64,
    /// 到期时间戳（秒，0 表示未知/长期）
    pub expire: Option<i64>,
}

impl TrafficInfo {
    /// 已用流量
    pub fn used(&self) -> u64 {
        self.upload.saturating_add(self.download)
    }
}

// ---------------------------------------------------------------------------
// 订阅
// ---------------------------------------------------------------------------

/// 订阅拉取方式（解决 IP 鉴权机场直连 403 问题）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubscriptionFetchMode {
    /// 自动：直连 → 本机 mihomo → 系统代理 → 自定义代理，依次回退
    #[default]
    Auto,
    /// 仅直连
    Direct,
    /// 仅走系统代理
    SystemProxy,
    /// 仅走自定义代理
    Custom,
}

/// 已保存的单条订阅档案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedSubscription {
    /// 稳定标识（由 URL 哈希生成）
    pub id: String,
    /// 显示名称
    pub name: String,
    /// 订阅地址
    pub url: String,
    /// 最近一次解析出的节点数
    pub proxy_count: Option<usize>,
    /// 最近一次成功更新时间
    pub last_updated: Option<DateTime<Utc>>,
    /// 最近一次解析出的流量信息
    pub traffic: Option<TrafficInfo>,
}

impl Default for SavedSubscription {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "我的订阅".to_string(),
            url: String::new(),
            proxy_count: None,
            last_updated: None,
            traffic: None,
        }
    }
}

/// 根据订阅 URL 生成稳定安全的短 ID（只含 `[0-9a-f]`，避免路径穿越）。
pub fn subscription_profile_id(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.trim().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("sub-{hash:016x}")
}

/// 订阅配置（配置页 1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubscriptionConfig {
    /// 是否启用订阅
    pub enabled: bool,
    /// 订阅地址（http(s) 或 file:// 本地文件）
    pub url: String,
    /// 显示名称
    pub name: String,
    /// 当前激活的订阅档案 ID
    pub active_id: Option<String>,
    /// 用户保存的多条订阅档案列表
    pub profiles: Vec<SavedSubscription>,
    /// 自动更新周期（小时），0 表示不自动更新
    pub update_interval_hours: u32,
    /// 请求 UA
    pub user_agent: String,
    /// 是否让 mihomo 直接以 proxy-provider 形式拉取（否则用本地缓存 file provider）
    pub use_remote_provider: bool,
    /// 最近一次成功更新时间（应用层维护）
    pub last_updated: Option<DateTime<Utc>>,
    /// 最近一次解析出的流量信息
    pub traffic: Option<TrafficInfo>,
    /// 最近一次解析出的节点数（应用层维护，用于 UI 展示）
    pub proxy_count: Option<usize>,
    /// 订阅拉取方式（自动/直连/系统代理/自定义）
    pub fetch_mode: SubscriptionFetchMode,
    /// 自定义拉取代理（如 http://127.0.0.1:7897；也可只填端口 7897）
    pub fetch_proxy: Option<String>,
}

impl Default for SubscriptionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            name: "我的订阅".to_string(),
            active_id: None,
            profiles: Vec::new(),
            update_interval_hours: defaults::UPDATE_INTERVAL_HOURS,
            user_agent: defaults::SUBSCRIPTION_UA.to_string(),
            use_remote_provider: true,
            last_updated: None,
            traffic: None,
            proxy_count: None,
            fetch_mode: SubscriptionFetchMode::Auto,
            fetch_proxy: None,
        }
    }
}

// ---------------------------------------------------------------------------
// 校园网探测
// ---------------------------------------------------------------------------

/// 探测协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProbeProtocol {
    /// TCP 连接
    #[default]
    Tcp,
    /// UDP DNS 查询（要求目标为 DNS 服务器）
    UdpDns,
    /// ICMP Ping（端口无意义，置 0；绑定物理网卡执行）
    Icmp,
}

/// 校园网探测目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProbeTarget {
    /// 展示名称
    pub name: String,
    /// 主机（IP 优先）
    pub host: String,
    /// 端口
    pub port: u16,
    /// 协议
    pub protocol: ProbeProtocol,
    /// 权重（越大越可信，0-100）
    pub weight: u8,
    /// 超时（毫秒）
    pub timeout_ms: u64,
}

impl Default for ProbeTarget {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: 443,
            protocol: ProbeProtocol::Tcp,
            weight: 60,
            timeout_ms: defaults::PROBE_TIMEOUT_MS,
        }
    }
}

/// 默认 Ping 校内网关探测目标（ping 通即 100% 校内）。
pub fn campus_ping_target() -> ProbeTarget {
    ProbeTarget {
        name: "校内网关(Ping)".into(),
        host: defaults::CAMPUS_PING_TARGET.into(),
        port: 0,
        protocol: ProbeProtocol::Icmp,
        weight: 100,
        timeout_ms: defaults::PING_TIMEOUT_MS,
    }
}

/// 默认探测列表（2026-10 实测可用）。
pub fn default_probe_targets() -> Vec<ProbeTarget> {
    vec![
        campus_ping_target(),
        ProbeTarget {
            name: "校内镜像站".into(),
            host: "10.176.52.2".into(),
            port: 443,
            protocol: ProbeProtocol::Tcp,
            weight: 100,
            timeout_ms: defaults::PROBE_TIMEOUT_MS,
        },
        ProbeTarget {
            name: "校内 DNS(UDP)".into(),
            host: defaults::CAMPUS_DNS.into(),
            port: 53,
            protocol: ProbeProtocol::UdpDns,
            weight: 90,
            timeout_ms: defaults::PROBE_TIMEOUT_MS,
        },
        ProbeTarget {
            name: "校内 DNS(TCP)".into(),
            host: defaults::CAMPUS_DNS.into(),
            port: 53,
            protocol: ProbeProtocol::Tcp,
            weight: 70,
            timeout_ms: defaults::PROBE_TIMEOUT_MS,
        },
        ProbeTarget {
            name: "校内应用服务".into(),
            host: "10.203.8.198".into(),
            port: 443,
            protocol: ProbeProtocol::Tcp,
            weight: 50,
            timeout_ms: defaults::PROBE_TIMEOUT_MS,
        },
    ]
}

/// 默认校内网段（本地 IP 信号）。
pub fn default_campus_cidrs() -> Vec<String> {
    vec![
        "10.188.0.0/16".into(),
        "202.120.0.0/16".into(),
        "2001:da8:8001::/48".into(),
    ]
}

// ---------------------------------------------------------------------------
// 校内 VPN
// ---------------------------------------------------------------------------

/// 校内 VPN（fdu-connect）配置（配置页 2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CampusVpnConfig {
    /// 是否启用校内 VPN
    pub enabled: bool,
    /// true：由 LabVPN 启动并托管 fdu-connect；false：复用已运行的实例
    pub managed: bool,
    /// 托管连接使用的协议。旧配置迁移时沿用 EasyConnect。
    pub protocol: CampusVpnProtocol,
    /// aTrust 登录域留空时从网关选择浏览器认证方式。
    pub login_domain: String,
    /// 上网账号
    pub username: String,
    /// 密码的密钥引用
    pub password_ref: Option<SecretRef>,
    /// TOTP secret 的密钥引用
    pub totp_secret_ref: Option<SecretRef>,
    /// 服务器地址
    pub server: String,
    /// 服务器端口
    pub port: u16,
    /// 服务器 IP 覆盖（留空则自动解析；校园网下建议用 IP 避免 fake-ip 干扰）
    pub server_ip_override: Option<String>,
    /// SOCKS 监听端口（托管模式下由 LabVPN 指定；复用模式下为用户已有端口）
    pub socks_port: u16,
    /// fdu-connect 可执行文件路径（留空则自动发现）
    pub binary_path: Option<String>,
    /// 传给 fdu-connect 的额外参数（高级）
    pub extra_args: Vec<String>,
    /// 是否自动检测校园网
    pub auto_detect_campus: bool,
    /// 校内时是否跳过 VPN（需求核心行为）
    pub skip_when_on_campus: bool,
    /// 探测目标
    pub probe_targets: Vec<ProbeTarget>,
    /// 校园网 IP 段信号
    pub campus_cidrs: Vec<String>,
    /// 强制走 RVPN 的额外域名（会同时写入 mihomo 校内规则）
    pub custom_proxy_domains: Vec<String>,
    /// 校园 VPN 默认路由（fdu-connect `proxy_all`）：
    /// 交给校内 VPN 的流量全部由 RVPN 隧道承载，不再由 RVPN 的域名/网段规则
    /// 判断为“直连”。用于访问 RVPN 未收录、但同样需要校内出口的域名
    /// （如旦挞 `static.fduhole.com` 这类解析到公网 CDN 的资源域）。
    pub proxy_all: bool,
    /// 禁用复旦专用配置（透传 fdu-connect）
    pub disable_fdu_config: bool,
    /// 禁用复旦 DNS（透传 fdu-connect）
    pub disable_fdu_dns: bool,
    /// TCP KeepAlive 探测终点（默认 223.5.5.5；53 端口会发 TCP DNS 查询做真实往返）
    pub keepalive_host: String,
    /// TCP KeepAlive 探测端口（默认 53）
    pub keepalive_port: u16,
    /// 可选的单条校内端口转发（由 fdu-connect 在 RVPN 内监听）。
    pub port_forwarding: Option<CampusPortForward>,
}

/// fdu-connect 校内 VPN 协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CampusVpnProtocol {
    /// 旧版 SSL VPN。
    EasyConnect,
    /// 新版零信任 VPN，使用浏览器认证。
    ATrust,
    /// Array Networks SSL VPN，官方客户端为 MotionPro，使用账号密码。
    MotionPro,
}

impl CampusVpnProtocol {
    /// 界面和提示中使用的名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::EasyConnect => "EasyConnect",
            Self::ATrust => "aTrust",
            Self::MotionPro => "MotionPro",
        }
    }

    /// 是否依赖内置连接程序：它按域名校验网关证书、上报校内资源，并自行维持会话。
    pub fn is_bridged(self) -> bool {
        matches!(self, Self::ATrust | Self::MotionPro)
    }
}

/// fdu-connect 端口转发配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampusPortForward {
    /// 转发协议。
    pub protocol: PortForwardProtocol,
    /// 本机监听地址，只允许回环地址，避免意外暴露校内服务。
    pub bind_address: String,
    /// RVPN 内的目标地址（IPv4:port）。
    pub remote_address: String,
}

impl CampusPortForward {
    /// 返回有效的回环监听地址。
    pub fn bind_endpoint(&self) -> Option<SocketAddr> {
        self.bind_address
            .trim()
            .parse::<SocketAddr>()
            .ok()
            .filter(|address| address.ip().is_loopback() && address.port() != 0)
    }

    /// 返回本机监听端口。
    pub fn bind_port(&self) -> Option<u16> {
        self.bind_endpoint().map(|address| address.port())
    }

    /// fdu-connect 的托管转发栈只支持 IPv4 文本地址。
    pub fn remote_endpoint(&self) -> Option<SocketAddrV4> {
        self.remote_address
            .trim()
            .parse::<SocketAddrV4>()
            .ok()
            .filter(|address| !address.ip().is_unspecified() && address.port() != 0)
    }
}

/// fdu-connect 支持的转发协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardProtocol {
    /// TCP 端口转发。
    Tcp,
    /// UDP 端口转发。
    Udp,
}

impl Default for CampusVpnConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            managed: true,
            protocol: CampusVpnProtocol::ATrust,
            login_domain: String::new(),
            username: String::new(),
            password_ref: Some(secret_keys::CAMPUS_PASSWORD.to_string()),
            totp_secret_ref: None,
            server: defaults::ATRUST_SERVER.to_string(),
            port: defaults::VPN_PORT,
            server_ip_override: None,
            socks_port: defaults::VPN_SOCKS_PORT,
            binary_path: None,
            extra_args: Vec::new(),
            auto_detect_campus: true,
            skip_when_on_campus: true,
            probe_targets: default_probe_targets(),
            campus_cidrs: default_campus_cidrs(),
            custom_proxy_domains: Vec::new(),
            proxy_all: true,
            disable_fdu_config: false,
            disable_fdu_dns: false,
            keepalive_host: "223.5.5.5".to_string(),
            keepalive_port: 53,
            port_forwarding: None,
        }
    }
}

// ---------------------------------------------------------------------------
// SSH 出站代理
// ---------------------------------------------------------------------------

/// SSH 认证方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SshAuth {
    /// 密码认证
    #[default]
    Password,
    /// 私钥认证
    PrivateKey,
}

/// SSH 绑定目标（域名或 CIDR，内容自动识别）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SshRoute {
    /// 域名（普通或 `*.` 前缀）或 IP/CIDR
    pub value: String,
}

/// 公网 SSH 转发代理配置（配置页 3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SshProxyConfig {
    /// 是否启用
    pub enabled: bool,
    /// 公网 IP / 域名
    pub host: String,
    /// SSH 端口
    pub port: u16,
    /// 用户名
    pub username: String,
    /// 认证方式
    pub auth: SshAuth,
    /// 密码的密钥引用
    pub password_ref: Option<SecretRef>,
    /// 私钥文件路径
    pub private_key_path: Option<String>,
    /// 私钥口令的密钥引用
    pub private_key_passphrase_ref: Option<SecretRef>,
    /// 固定 host key（可选，mihomo `host-key` 字段）
    pub host_keys: Vec<String>,
    /// 绑定走 SSH 的域名/CIDR
    pub routes: Vec<SshRoute>,
}

impl SshProxyConfig {
    /// 配置了目标才需要加载凭据，空行不算目标。
    pub fn routes_configured(&self) -> bool {
        self.enabled
            && self
                .routes
                .iter()
                .any(|route| !route.value.trim().is_empty())
    }
}

impl Default for SshProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 22,
            username: String::new(),
            auth: SshAuth::Password,
            password_ref: Some(secret_keys::SSH_PASSWORD.to_string()),
            private_key_path: None,
            private_key_passphrase_ref: None,
            host_keys: Vec::new(),
            routes: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 路由 / 规则
// ---------------------------------------------------------------------------

/// 分流预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoutingPreset {
    /// 智能分流（默认）：校内 → 校内，国内直连，国外走订阅，支持 SSH
    #[default]
    Smart,
    /// 极简：只保留三类出口（校内 / SSH / 订阅）
    Minimal,
    /// 严格：开启广告拦截与完整国内规则，其它全走订阅
    Strict,
    /// 全局代理
    Global,
    /// 全部直连（排障用）
    Direct,
}

impl RoutingPreset {
    /// 稳定 ID（前端同源常量）
    pub fn id(self) -> &'static str {
        match self {
            Self::Smart => "smart",
            Self::Minimal => "minimal",
            Self::Strict => "strict",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }

    /// 中文名称
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Smart => "智能分流",
            Self::Minimal => "极简模式",
            Self::Strict => "严格分流",
            Self::Global => "全局代理",
            Self::Direct => "全部直连",
        }
    }

    /// 中文说明
    pub fn description_zh(self) -> &'static str {
        match self {
            Self::Smart => {
                "校内走 VPN、国内直连、国外与 AI 走订阅。未收录流量默认走订阅，避免直连暴露地址"
            }
            Self::Minimal => "仅区分校内 / SSH / 订阅三类出口，不做国内直连",
            Self::Strict => "开启广告拦截。国内域名与 IP 直连，AI 与其余流量走订阅",
            Self::Global => "所有流量都走代理（仍保留防环与局域网直连）",
            Self::Direct => "全部直连，仅用于排查网络问题",
        }
    }
}

/// DNS 配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DnsConfig {
    /// 是否启用 fake-ip（推荐开启，TUN 模式必需）
    pub fake_ip: bool,
    /// 主 DNS 列表
    pub nameservers: Vec<String>,
    /// 解析订阅/SSH 服务器域名用的 DNS（直连）
    pub proxy_server_nameservers: Vec<String>,
    /// 校内 DNS
    pub campus_dns: String,
    /// 额外 fake-ip 过滤域名（保持真实解析）
    pub fake_ip_filter_extra: Vec<String>,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            fake_ip: true,
            nameservers: vec!["223.5.5.5".into(), "119.29.29.29".into()],
            proxy_server_nameservers: vec!["223.5.5.5".into()],
            campus_dns: defaults::CAMPUS_DNS.into(),
            fake_ip_filter_extra: Vec::new(),
        }
    }
}

/// 路由与规则配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RoutingConfig {
    /// 预设
    pub preset: RoutingPreset,
    /// 自定义规则（mihomo rules 语法，逐行一条）
    pub custom_rules: Vec<String>,
    /// 自定义规则是否插到最高优先级（10/8 规则之前）
    pub custom_rules_high_priority: bool,
    /// 导入的分流档案，未导入时保留原有行为。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_rules: Option<std::sync::Arc<crate::rules::import::Profile>>,
    /// 是否拦截广告域名
    pub adblock: bool,
    /// 是否启用预制的全面分流（MetaCubeX 国内 / 非中国大陆 / AI 规则集）
    pub geo_rules: bool,
    /// 是否启用增强规则集（ACL4SSR 远程 rule-provider，需要联网）
    pub enhanced_rules: bool,
    /// DNS 配置
    pub dns: DnsConfig,
    /// 额外走校内的域名（同时透传给 fdu-connect 的 custom_proxy_domain）
    pub extra_campus_domains: Vec<String>,
}

impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            preset: RoutingPreset::Smart,
            custom_rules: Vec::new(),
            custom_rules_high_priority: false,
            imported_rules: None,
            adblock: false,
            geo_rules: true,
            enhanced_rules: false,
            dns: DnsConfig::default(),
            extra_campus_domains: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 网络分析
// ---------------------------------------------------------------------------

/// 默认 AI 平台域名（用于出口 IP 长期跟踪）。
pub fn default_ai_domains() -> Vec<String> {
    [
        "chatgpt.com",
        "openai.com",
        "oaistatic.com",
        "oaiusercontent.com",
        "claude.ai",
        "anthropic.com",
        "gemini.google.com",
        "bard.google.com",
        "perplexity.ai",
        "copilot.microsoft.com",
    ]
    .iter()
    .map(|domain| (*domain).to_string())
    .collect()
}

/// 网络分析（流量历史 / 出口 IP / AI 平台）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnalyticsConfig {
    /// 是否启用后台采样
    pub enabled: bool,
    /// 流量采样间隔（秒）
    pub sample_interval_seconds: u64,
    /// 出口 IP 采样间隔（秒）
    pub egress_interval_seconds: u64,
    /// 数据保留天数
    pub retention_days: u32,
    /// AI 平台域名（含用户自定义，可加前缀）
    pub ai_domains: Vec<String>,
}

impl Default for AnalyticsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            sample_interval_seconds: 15,
            egress_interval_seconds: 300,
            retention_days: 90,
            ai_domains: default_ai_domains(),
        }
    }
}

// ---------------------------------------------------------------------------
// 代理节点选择
// ---------------------------------------------------------------------------

/// 节点选择模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeSelectionMode {
    /// 自动：按自定义测速 URL 与间隔选择延迟最低的节点
    #[default]
    Auto,
    /// 手动：固定使用指定节点（热切换，无需重启核心）
    Manual,
}

/// 国外订阅节点的选择策略。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeSelectionConfig {
    /// 选择模式
    pub mode: NodeSelectionMode,
    /// 手动模式下固定的节点名称
    pub selected: Option<String>,
    /// 自动测速使用的 URL（经过代理）
    pub test_url: String,
    /// 自动测速间隔（秒）
    pub interval_seconds: u64,
    /// 切换容差（毫秒，延迟差小于该值不切换）
    pub tolerance_ms: u64,
}

impl Default for NodeSelectionConfig {
    fn default() -> Self {
        Self {
            mode: NodeSelectionMode::Auto,
            selected: None,
            test_url: defaults::NODE_TEST_URL.to_string(),
            interval_seconds: defaults::NODE_TEST_INTERVAL_SECS,
            tolerance_ms: defaults::NODE_TOLERANCE_MS,
        }
    }
}

// ---------------------------------------------------------------------------
// 引擎
// ---------------------------------------------------------------------------

/// TUN 协议栈。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TunStack {
    /// 系统栈（性能好，Unix 推荐）
    System,
    /// gVisor（兼容性好，Windows 推荐）
    Gvisor,
    /// 混合（默认）
    #[default]
    Mixed,
}

impl TunStack {
    /// mihomo 配置值
    pub fn as_mihomo(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Gvisor => "gvisor",
            Self::Mixed => "mixed",
        }
    }
}

/// TUN 配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TunConfig {
    /// 是否启用 TUN（关闭则使用系统代理模式）
    pub enabled: bool,
    /// 协议栈
    pub stack: TunStack,
    /// MTU
    pub mtu: u16,
    /// 是否劫持 DNS
    pub dns_hijack: bool,
    /// 严格路由（Windows 下可作为排障开关）
    pub strict_route: bool,
    /// 路由排除地址（额外，例如其他 VPN 服务器）
    pub route_exclude_extra: Vec<String>,
}

impl Default for TunConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            stack: TunStack::Mixed,
            mtu: 1500,
            dns_hijack: true,
            strict_route: false,
            route_exclude_extra: Vec::new(),
        }
    }
}

/// 代理引擎配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EngineConfig {
    /// 混合代理端口（HTTP + SOCKS）
    pub mixed_port: u16,
    /// REST 控制端口
    pub controller_port: u16,
    /// 控制端口 secret 的密钥引用
    pub controller_secret_ref: SecretRef,
    /// TUN 配置
    pub tun: TunConfig,
    /// 是否设置系统代理（TUN 模式下通常关闭）
    pub system_proxy: bool,
    /// 是否允许局域网设备接入
    pub allow_lan: bool,
    /// 是否启用 IPv6
    pub ipv6: bool,
    /// 日志级别：silent/error/warning/info/debug
    pub log_level: String,
    /// 启动时自动连接
    pub connect_on_launch: bool,
    /// 连接前自动关闭本机其他代理程序（避免它们抢占系统代理/端口）
    pub close_other_proxies: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            mixed_port: defaults::MIXED_PORT,
            controller_port: defaults::CONTROLLER_PORT,
            controller_secret_ref: secret_keys::CONTROLLER_SECRET.to_string(),
            tun: TunConfig::default(),
            system_proxy: true,
            allow_lan: false,
            ipv6: false,
            log_level: "info".to_string(),
            connect_on_launch: false,
            close_other_proxies: false,
        }
    }
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

/// 主题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// 跟随系统
    #[default]
    System,
    /// 浅色
    Light,
    /// 深色
    Dark,
}

/// 主题色板预设（每个预设同时支持浅色与深色模式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreset {
    /// 西瓜大王
    #[default]
    Watermelon,
    /// 暖陶砂
    Claude,
    /// 极简钴蓝（Linear / Vercel）
    Cobalt,
    /// 森境翡翠（Emerald）
    Emerald,
    /// 星云紫暮（Raycast / Arc）
    Violet,
    /// 纯净黑白（Monochrome）
    Mono,
}

/// 语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    /// 简体中文
    #[default]
    #[serde(alias = "zh-CN", alias = "zh_CN", alias = "zh")]
    ZhCn,
    /// English
    #[serde(alias = "en-US", alias = "en_US", alias = "en")]
    EnUs,
}

/// 界面配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiConfig {
    /// 主题明暗模式
    pub theme: Theme,
    /// 主题配色风格
    pub theme_preset: ThemePreset,
    /// 语言
    pub language: Language,
    /// 是否显示托盘图标
    pub tray: bool,
    /// 是否开机自启
    pub auto_launch: bool,
    /// 是否完成首次配置向导
    pub setup_completed: bool,
    /// 向导步骤（0-3）
    pub setup_step: u8,
    /// 是否显示实时流量图
    pub traffic_graph: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            theme_preset: ThemePreset::default(),
            language: Language::ZhCn,
            tray: true,
            auto_launch: false,
            setup_completed: false,
            setup_step: 0,
            traffic_graph: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 更新检查
// ---------------------------------------------------------------------------

/// 应用更新检查配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateConfig {
    /// 启动时自动检查更新
    pub auto_check: bool,
    /// 用户选择「忽略此版本」的版本号（如 `0.1.12`）
    pub skipped_version: Option<String>,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            auto_check: true,
            skipped_version: None,
        }
    }
}

// ---------------------------------------------------------------------------
// 根配置
// ---------------------------------------------------------------------------

/// 双校模式的第二个出口。固定同济网关，凭据仍由密钥库按网关隔离。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TongjiVpnConfig {
    /// 默认关闭，不改变旧配置的连接行为。
    pub enabled: bool,
    /// 托管 MotionPro，或显式复用本机 SOCKS5。
    pub managed: bool,
    /// 同济统一身份认证账号。
    pub username: String,
    /// 同济专用回环端口。
    pub socks_port: u16,
    /// 额外走同济的域名。
    pub domains: Vec<String>,
}

impl Default for TongjiVpnConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            managed: true,
            username: String::new(),
            socks_port: defaults::VPN_SOCKS_PORT + 1,
            domains: Vec::new(),
        }
    }
}

impl TongjiVpnConfig {
    /// 从独立的默认值构造同济连接，不继承复旦密码、探测、端口转发和可执行文件。
    pub fn connection(&self) -> CampusVpnConfig {
        CampusVpnConfig {
            enabled: self.enabled,
            managed: self.managed,
            username: self.username.trim().to_string(),
            protocol: CampusVpnProtocol::MotionPro,
            server: defaults::TONGJI_VPN_SERVER.to_string(),
            socks_port: self.socks_port,
            auto_detect_campus: false,
            skip_when_on_campus: false,
            password_ref: None,
            custom_proxy_domains: self.domains.clone(),
            ..Default::default()
        }
    }
}

/// LabVPN 全部持久化配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppConfig {
    /// 配置版本
    pub version: u32,
    /// 订阅
    pub subscription: SubscriptionConfig,
    /// 校内 VPN
    pub campus_vpn: CampusVpnConfig,
    /// 复旦与同济同时连接时的同济专用配置。
    pub tongji_vpn: TongjiVpnConfig,
    /// SSH 代理
    pub ssh_proxy: SshProxyConfig,
    /// 代理节点选择
    pub node_selection: NodeSelectionConfig,
    /// 网络分析
    pub analytics: AnalyticsConfig,
    /// 路由规则
    pub routing: RoutingConfig,
    /// 引擎
    pub engine: EngineConfig,
    /// 界面
    pub ui: UiConfig,
    /// 更新检查
    pub update: UpdateConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            subscription: SubscriptionConfig::default(),
            campus_vpn: CampusVpnConfig::default(),
            tongji_vpn: TongjiVpnConfig::default(),
            ssh_proxy: SshProxyConfig::default(),
            node_selection: NodeSelectionConfig::default(),
            analytics: AnalyticsConfig::default(),
            routing: RoutingConfig::default(),
            engine: EngineConfig::default(),
            ui: UiConfig::default(),
            update: UpdateConfig::default(),
        }
    }
}

/// 校验级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueLevel {
    /// 阻断性问题（无法连接）
    Error,
    /// 警告（可以连接但可能不符合预期）
    Warn,
}

/// 单条校验结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationIssue {
    /// 字段路径，如 `subscription.url`
    pub field: String,
    /// 级别
    pub level: IssueLevel,
    /// 说明（中文，直接展示给用户）
    pub message: String,
}

impl ValidationIssue {
    fn error(field: &str, message: impl Into<String>) -> Self {
        Self {
            field: field.to_string(),
            level: IssueLevel::Error,
            message: message.into(),
        }
    }

    fn warn(field: &str, message: impl Into<String>) -> Self {
        Self {
            field: field.to_string(),
            level: IssueLevel::Warn,
            message: message.into(),
        }
    }
}

impl AppConfig {
    /// 双校模式以复旦为主配置。主开关关闭时，两条连接都停用。
    pub fn dual_campus(&self) -> bool {
        self.campus_vpn.enabled
            && self.tongji_vpn.enabled
            && self.campus_vpn.school() == School::Fudan
    }

    /// 两校登录网关和认证入口共用防环规则与 DNS 例外。
    pub fn campus_control_hosts(&self) -> Vec<String> {
        let mut hosts = self.campus_vpn.control_hosts();
        if self.dual_campus() {
            hosts.extend(self.tongji_vpn.connection().control_hosts());
        }
        hosts
    }

    fn validate_dual(&self, issues: &mut Vec<ValidationIssue>) {
        let second = &self.tongji_vpn;
        if !second.enabled || !self.campus_vpn.enabled {
            return;
        }
        if !self.dual_campus() || self.campus_vpn.protocol == CampusVpnProtocol::MotionPro {
            issues.push(ValidationIssue::error(
                "tongjiVpn.enabled",
                "双校连接需要将主网关设为复旦 / Set Fudan as the primary gateway for dual VPN",
            ));
        }
        if second.managed && second.username.trim().is_empty() {
            issues.push(ValidationIssue::error(
                "tongjiVpn.username",
                "请填写同济统一身份认证账号 / Enter your Tongji account",
            ));
        }
        let port = second.socks_port;
        if port == 0
            || [
                self.engine.mixed_port,
                self.engine.controller_port,
                self.campus_vpn.socks_port,
            ]
            .contains(&port)
            || self
                .campus_vpn
                .port_forwarding
                .as_ref()
                .and_then(CampusPortForward::bind_port)
                == Some(port)
        {
            issues.push(ValidationIssue::error(
                "tongjiVpn.socksPort",
                "同济 SOCKS5 必须使用独立端口 / Use a separate Tongji SOCKS5 port",
            ));
        }
        if second.domains.iter().any(|domain| !util::is_domain(domain)) {
            issues.push(ValidationIssue::error(
                "tongjiVpn.domains",
                "同济额外域名无效 / Invalid additional Tongji domain",
            ));
        }
    }

    /// 完整校验，返回所有问题（按字段排序稳定）。
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        self.validate_ports(&mut issues);
        self.validate_subscription(&mut issues);
        self.validate_campus(&mut issues);
        self.validate_dual(&mut issues);
        self.validate_ssh(&mut issues);
        self.validate_node_selection(&mut issues);
        self.validate_routing(&mut issues);
        self.validate_engine(&mut issues);
        issues.sort_by(|a, b| a.field.cmp(&b.field));
        issues
    }

    /// 是否满足连接条件（无阻断性问题）。
    pub fn can_connect(&self) -> bool {
        !self
            .validate()
            .iter()
            .any(|issue| issue.level == IssueLevel::Error)
    }

    /// 是否已完成至少一项核心服务配置（用于同步消除首次配置向导提示）。
    pub fn has_configured_service(&self) -> bool {
        (self.subscription.enabled && !self.subscription.url.trim().is_empty())
            || !self.subscription.profiles.is_empty()
            || self.subscription.last_updated.is_some()
            || (self.campus_vpn.enabled
                && (!self.campus_vpn.managed
                    || (self.campus_vpn.protocol == CampusVpnProtocol::EasyConnect
                        && !self.campus_vpn.username.trim().is_empty())))
            || (self.ssh_proxy.enabled && !self.ssh_proxy.host.trim().is_empty())
    }

    /// 仅错误列表。
    pub fn errors(&self) -> Vec<ValidationIssue> {
        self.validate()
            .into_iter()
            .filter(|issue| issue.level == IssueLevel::Error)
            .collect()
    }

    fn validate_ports(&self, issues: &mut Vec<ValidationIssue>) {
        for (field, port) in [
            ("engine.mixedPort", self.engine.mixed_port),
            ("engine.controllerPort", self.engine.controller_port),
            ("campusVpn.socksPort", self.campus_vpn.socks_port),
        ] {
            if port == 0 {
                issues.push(ValidationIssue::error(field, "端口不能为 0"));
            } else if port < 1024 {
                issues.push(ValidationIssue::warn(
                    field,
                    "低于 1024 的端口可能需要管理员权限",
                ));
            }
        }
        if self.engine.mixed_port == self.engine.controller_port {
            issues.push(ValidationIssue::error(
                "engine.mixedPort",
                "混合代理端口不能与控制端口相同",
            ));
        }
        if self.campus_vpn.enabled {
            let socks = self.campus_vpn.socks_port;
            if socks == self.engine.mixed_port || socks == self.engine.controller_port {
                issues.push(ValidationIssue::error(
                    "campusVpn.socksPort",
                    "校内 SOCKS5 端口不能与混合代理或控制端口相同 / Campus SOCKS5 must use a separate port",
                ));
            }
        }
        self.validate_port_forwarding(issues);
    }

    fn validate_port_forwarding(&self, issues: &mut Vec<ValidationIssue>) {
        if !self.campus_vpn.enabled {
            return;
        }
        let Some(forward) = self.campus_vpn.port_forwarding.as_ref() else {
            return;
        };
        if !self.campus_vpn.managed {
            issues.push(ValidationIssue::error(
                "campusVpn.portForwarding",
                "端口转发需要由 LabVPN 托管 fdu-connect / Port forwarding requires managed fdu-connect",
            ));
        }
        match forward.bind_port() {
            None => issues.push(ValidationIssue::error(
                "campusVpn.portForwarding.bindAddress",
                "本地监听必须使用回环地址和非零端口 / Bind requires a loopback address and nonzero port",
            )),
            Some(port) if [
                self.engine.mixed_port,
                self.engine.controller_port,
                self.campus_vpn.socks_port,
            ]
            .contains(&port) => issues.push(ValidationIssue::error(
                "campusVpn.portForwarding.bindAddress",
                "端口转发监听端口必须独立于 LabVPN 和校内 SOCKS5 端口 / Forward bind port must be separate",
            )),
            Some(_) => {}
        }
        if forward.remote_endpoint().is_none() {
            issues.push(ValidationIssue::error(
                "campusVpn.portForwarding.remoteAddress",
                "托管端口转发的远端必须是 IPv4 地址和非零端口 / Managed forward requires an IPv4 destination and nonzero port",
            ));
        }
    }

    fn validate_subscription(&self, issues: &mut Vec<ValidationIssue>) {
        let sub = &self.subscription;
        if !sub.enabled {
            if self.routing.preset == RoutingPreset::Smart && self.campus_vpn.enabled {
                issues.push(ValidationIssue::warn(
                    "subscription.url",
                    "未启用订阅时，国外流量将没有可用出口（仅能直连/校内）",
                ));
            }
            return;
        }
        let url = sub.url.trim();
        if url.is_empty() {
            issues.push(ValidationIssue::error(
                "subscription.url",
                "已启用订阅，但订阅地址为空",
            ));
        } else if !(url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("file://"))
        {
            issues.push(ValidationIssue::error(
                "subscription.url",
                "订阅地址必须是 http(s):// 或 file://",
            ));
        }
        if sub.fetch_mode == SubscriptionFetchMode::Custom {
            let proxy = sub.fetch_proxy.as_deref().map(str::trim).unwrap_or("");
            if proxy.is_empty() {
                issues.push(ValidationIssue::error(
                    "subscription.fetchProxy",
                    "订阅拉取方式为「自定义代理」时需要填写代理地址",
                ));
            } else if !proxy.starts_with("http://")
                && !proxy.starts_with("https://")
                && proxy.parse::<u16>().is_err()
            {
                issues.push(ValidationIssue::error(
                    "subscription.fetchProxy",
                    "代理地址需为 http(s)://host:port 或纯端口号",
                ));
            }
        }
    }

    fn validate_campus(&self, issues: &mut Vec<ValidationIssue>) {
        let vpn = &self.campus_vpn;
        if !vpn.enabled {
            return;
        }
        if vpn.managed {
            // aTrust 在浏览器窗口中登录，不需要账号。
            if vpn.protocol != CampusVpnProtocol::ATrust && vpn.username.trim().is_empty() {
                issues.push(ValidationIssue::error(
                    "campusVpn.username",
                    if vpn.protocol == CampusVpnProtocol::MotionPro {
                        "请填写统一身份认证账号"
                    } else {
                        "请填写上网账号"
                    },
                ));
            }
            if vpn.protocol == CampusVpnProtocol::EasyConnect && vpn.password_ref.is_none() {
                issues.push(ValidationIssue::error(
                    "campusVpn.password",
                    "请填写上网密码",
                ));
            }
            if vpn.protocol == CampusVpnProtocol::EasyConnect && vpn.server.trim().is_empty() {
                issues.push(ValidationIssue::error(
                    "campusVpn.server",
                    "校内 VPN 服务器地址不能为空",
                ));
            }
            if vpn.protocol.is_bridged() && !vpn.gateway_host_valid() {
                let name = vpn.protocol.label();
                issues.push(ValidationIssue::error(
                    "campusVpn.server",
                    format!("{name} 需要网关域名和有效端口 / {name} requires a gateway hostname and valid port"),
                ));
            }
        }
        if let Some(ip) = vpn.server_ip_override.as_deref() {
            if !ip.trim().is_empty() && util::parse_ip(ip).is_none() {
                issues.push(ValidationIssue::warn(
                    "campusVpn.serverIpOverride",
                    "服务器 IP 覆盖不是合法 IP，将忽略",
                ));
            }
        }
        for target in &vpn.probe_targets {
            let port_required = !matches!(target.protocol, ProbeProtocol::Icmp);
            if target.host.trim().is_empty() || (port_required && target.port == 0) {
                issues.push(ValidationIssue::warn(
                    "campusVpn.probeTargets",
                    format!("探测目标「{}」配置不完整，已忽略", target.name),
                ));
            }
        }
        if vpn.probe_targets.is_empty() && vpn.auto_detect_campus {
            issues.push(ValidationIssue::warn(
                "campusVpn.probeTargets",
                "没有任何探测目标，校园网检测只能依赖本地 IP 段",
            ));
        }
        for cidr in &vpn.campus_cidrs {
            if !util::is_ip_or_cidr(cidr) {
                issues.push(ValidationIssue::warn(
                    "campusVpn.campusCidrs",
                    format!("无效的校内网段：{cidr}"),
                ));
            }
        }
        for domain in &vpn.custom_proxy_domains {
            if !util::is_domain(domain) {
                issues.push(ValidationIssue::warn(
                    "campusVpn.customProxyDomains",
                    format!("无效的域名：{domain}"),
                ));
            }
        }
        if !vpn.auto_detect_campus {
            issues.push(ValidationIssue::warn(
                "campusVpn.autoDetectCampus",
                "已关闭校园网自动检测：在校内时也会尝试连接 VPN",
            ));
        }
    }

    fn validate_node_selection(&self, issues: &mut Vec<ValidationIssue>) {
        let node = &self.node_selection;
        let test_url = node.test_url.trim();
        if node.mode == NodeSelectionMode::Auto {
            if test_url.is_empty() {
                issues.push(ValidationIssue::error(
                    "nodeSelection.testUrl",
                    "自动选择节点需要填写测速 URL",
                ));
            } else if !test_url.starts_with("http://") && !test_url.starts_with("https://") {
                issues.push(ValidationIssue::error(
                    "nodeSelection.testUrl",
                    "测速 URL 必须以 http:// 或 https:// 开头",
                ));
            }
            if !(30..=3600).contains(&node.interval_seconds) {
                issues.push(ValidationIssue::error(
                    "nodeSelection.intervalSeconds",
                    "自动测速间隔应在 30–3600 秒之间",
                ));
            }
        } else if node
            .selected
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            issues.push(ValidationIssue::warn(
                "nodeSelection.selected",
                "手动模式未指定节点，将使用第一个可用节点",
            ));
        }
    }

    fn validate_ssh(&self, issues: &mut Vec<ValidationIssue>) {
        let ssh = &self.ssh_proxy;
        if !ssh.enabled {
            return;
        }
        if ssh.host.trim().is_empty() {
            issues.push(ValidationIssue::error(
                "sshProxy.host",
                "请填写 SSH 公网地址",
            ));
        }
        if ssh.username.trim().is_empty() {
            issues.push(ValidationIssue::error(
                "sshProxy.username",
                "请填写 SSH 用户名",
            ));
        }
        match ssh.auth {
            SshAuth::Password => {
                if ssh.password_ref.is_none() {
                    issues.push(ValidationIssue::error(
                        "sshProxy.password",
                        "密码认证需要填写 SSH 密码",
                    ));
                }
            }
            SshAuth::PrivateKey => {
                let path = ssh.private_key_path.as_deref().unwrap_or_default();
                if path.trim().is_empty() {
                    issues.push(ValidationIssue::error(
                        "sshProxy.privateKeyPath",
                        "私钥认证需要选择私钥文件",
                    ));
                }
            }
        }
        for route in &ssh.routes {
            let value = route.value.trim();
            if value.is_empty() {
                issues.push(ValidationIssue::warn(
                    "sshProxy.routes",
                    "存在空的 SSH 绑定目标，已忽略",
                ));
            } else if !util::is_domain(value) && !util::is_ip_or_cidr(value) {
                issues.push(ValidationIssue::warn(
                    "sshProxy.routes",
                    format!("无法识别的绑定目标：{value}"),
                ));
            }
        }
        if ssh.routes.iter().all(|route| route.value.trim().is_empty()) {
            issues.push(ValidationIssue::warn(
                "sshProxy.routes",
                "SSH 未绑定任何域名/IP，配置不会生效",
            ));
        }
    }

    fn validate_routing(&self, issues: &mut Vec<ValidationIssue>) {
        if self
            .routing
            .imported_rules
            .as_ref()
            .is_some_and(|profile| !profile.valid())
        {
            issues.push(ValidationIssue::error(
                "routing.importedRules",
                "导入的规则档案无效 / Invalid imported routing profile",
            ));
        }
        for (index, rule) in self.routing.custom_rules.iter().enumerate() {
            if rule.trim().is_empty() {
                continue;
            }
            if let Err(err) = crate::rules::custom::validate_syntax(rule) {
                issues.push(ValidationIssue::warn(
                    "routing.customRules",
                    format!("第 {} 条自定义规则被忽略：{err}", index + 1),
                ));
            }
        }
        for domain in &self.routing.extra_campus_domains {
            if !util::is_domain(domain) {
                issues.push(ValidationIssue::warn(
                    "routing.extraCampusDomains",
                    format!("无效的校内例外域名：{domain}"),
                ));
            }
        }
    }

    fn validate_engine(&self, issues: &mut Vec<ValidationIssue>) {
        if self.engine.log_level.trim().is_empty() {
            issues.push(ValidationIssue::warn(
                "engine.logLevel",
                "日志级别为空，将使用 info",
            ));
        }
        if self.engine.tun.mtu < 576 {
            issues.push(ValidationIssue::warn(
                "engine.tun.mtu",
                "MTU 过小，可能导致连接异常（建议 1500）",
            ));
        }
    }

    /// 从 JSON 迁移到当前版本。
    pub fn migrate_json(mut value: serde_json::Value) -> CoreResult<Self> {
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32;
        if version > CONFIG_VERSION {
            return Err(CoreError::Validation(format!(
                "配置版本 {version} 高于当前程序支持的 {CONFIG_VERSION}，请升级 LabVPN"
            )));
        }
        if version < 3 {
            // 已保存的账号和网关继续使用旧协议，即使之前采用了非默认域名。
            if value.get("campusVpn").is_none() {
                value["campusVpn"] = serde_json::json!({});
            }
            if let Some(vpn) = value["campusVpn"].as_object_mut() {
                vpn.entry("protocol")
                    .or_insert_with(|| serde_json::json!("easyconnect"));
                if vpn.get("protocol").and_then(serde_json::Value::as_str) == Some("easyconnect") {
                    vpn.entry("server")
                        .or_insert_with(|| serde_json::json!(defaults::VPN_SERVER));
                }
            }
        }
        let mut config: AppConfig = serde_json::from_value(value)?;
        if version < 4 {
            config.campus_vpn.leave_tongji_atrust();
        }
        config.version = CONFIG_VERSION;
        config.ensure_new_defaults();
        if !config.ui.setup_completed && config.has_configured_service() {
            config.ui.setup_completed = true;
        }
        Ok(config)
    }

    /// 旧配置迁移时补齐新增的默认信号与多订阅档案（不覆盖用户自定义探测目标）。
    pub fn ensure_new_defaults(&mut self) {
        let has_ping = self.campus_vpn.probe_targets.iter().any(|target| {
            target.protocol == ProbeProtocol::Icmp
                && target.host.trim() == defaults::CAMPUS_PING_TARGET
        });
        if !has_ping {
            self.campus_vpn
                .probe_targets
                .insert(0, campus_ping_target());
        }
        let active_url = self.subscription.url.trim();
        if !active_url.is_empty() && self.subscription.profiles.is_empty() {
            let id = subscription_profile_id(active_url);
            self.subscription.profiles.push(SavedSubscription {
                id: id.clone(),
                name: if self.subscription.name.trim().is_empty() {
                    "我的订阅".to_string()
                } else {
                    self.subscription.name.clone()
                },
                url: active_url.to_string(),
                proxy_count: self.subscription.proxy_count,
                last_updated: self.subscription.last_updated,
                traffic: self.subscription.traffic.clone(),
            });
            self.subscription.active_id = Some(id);
        }
    }

    /// 序列化为 JSON 字符串（格式化）。
    pub fn to_json(&self) -> CoreResult<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

impl CampusVpnConfig {
    /// 网关是否以域名填写：证书和认证回调都按域名校验。
    pub fn gateway_host_valid(&self) -> bool {
        let host = self.server.trim();
        self.port != 0
            && !host.starts_with("*.")
            && !host.ends_with('.')
            && !host.contains('_')
            && util::parse_ip(host).is_none()
            && util::is_domain(host)
    }

    /// 由服务器地址识别学校。
    pub fn school(&self) -> School {
        School::from_server(&self.server)
    }

    /// 登录密码在密钥库中的键。
    ///
    /// MotionPro 按网关分开保存：换学校后不会把原来的密码发给另一所学校。
    pub fn password_key(&self) -> String {
        if self.protocol == CampusVpnProtocol::MotionPro {
            let server = self.server.trim().to_ascii_lowercase();
            return format!("campus_vpn.motionpro:{server}");
        }
        self.password_ref
            .clone()
            .unwrap_or_else(|| secret_keys::CAMPUS_PASSWORD.to_string())
    }

    /// 同济的 aTrust 不接受普通账号，0.3.0 保存的设置改用学校公布的 MotionPro 网关。
    fn leave_tongji_atrust(&mut self) {
        let server = self.server.trim();
        if !self.managed
            || self.protocol != CampusVpnProtocol::ATrust
            || !server.eq_ignore_ascii_case(defaults::TONGJI_ATRUST_SERVER)
        {
            return;
        }
        self.protocol = CampusVpnProtocol::MotionPro;
        self.server = defaults::TONGJI_VPN_SERVER.to_string();
        self.port = defaults::VPN_PORT;
        self.server_ip_override = None;
        // aTrust 不使用账号，留下的可能属于之前的学校。
        self.username.clear();
    }

    fn managed_bridge(&self) -> bool {
        self.enabled && self.managed && self.protocol.is_bridged()
    }

    /// 是否按网关下发的资源分流。复旦使用内置规则集；复用模式拿不到网关资源。
    pub fn uses_gateway_routes(&self) -> bool {
        self.managed_bridge() && self.school() != School::Fudan
    }

    /// 解析托管网关时使用的公共 DNS，`None` 表示沿用系统解析。
    pub fn gateway_dns(&self) -> Option<&'static str> {
        let server = self.server.trim();
        let known = [
            defaults::ATRUST_SERVER,
            defaults::TONGJI_VPN_SERVER,
            defaults::TONGJI_ATRUST_SERVER,
        ]
        .iter()
        .any(|host| server.eq_ignore_ascii_case(host));
        (self.managed_bridge() && known).then_some(defaults::GATEWAY_PUBLIC_DNS)
    }

    /// 适用于当前学校的探测目标。
    ///
    /// 内置目标都在复旦校内。同济与复旦的出口同在 202.120.0.0/16，
    /// 沿用它们会误判网络位置，因此同济只使用用户自己填写的目标。
    pub fn active_probe_targets(&self) -> Vec<ProbeTarget> {
        let mut targets = self.probe_targets.clone();
        if self.school() == School::Tongji {
            let fudan = default_probe_targets();
            targets.retain(|target| !fudan.iter().any(|item| item.host == target.host));
        }
        targets
    }

    /// 适用于当前学校的校内网段，取舍同 [`Self::active_probe_targets`]。
    pub fn active_campus_cidrs(&self) -> Vec<String> {
        let mut cidrs = self.campus_cidrs.clone();
        if self.school() == School::Tongji {
            let fudan = default_campus_cidrs();
            cidrs.retain(|cidr| !fudan.contains(cidr));
        }
        cidrs
    }

    /// 返回必须直连并绕过 Fake-IP / 校内 DNS 的校内 VPN 控制面与认证域名。
    pub fn control_hosts(&self) -> Vec<String> {
        if !self.enabled {
            return Vec::new();
        }
        let server = self.server.trim().to_ascii_lowercase();
        let mut hosts = Vec::new();
        if !server.is_empty() && util::parse_ip(&server).is_none() {
            hosts.push(server.clone());
        }
        let sign_in: &[&str] = match self.school() {
            School::Fudan => &[
                defaults::ATRUST_IDP,
                defaults::FUDAN_UIS,
                defaults::VPN_SERVER,
                defaults::ATRUST_SERVER,
            ],
            School::Tongji if self.protocol == CampusVpnProtocol::ATrust => &[defaults::TONGJI_IDP],
            School::Tongji | School::Other => &[],
        };
        hosts.extend(sign_in.iter().map(|host| host.to_string()));
        hosts.sort();
        hosts.dedup();
        hosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_enough() {
        let mut config = AppConfig::default();
        // 默认配置使用 aTrust 浏览器认证，不含致命错误，也不应 panic 或产生空消息
        let issues = config.validate();
        assert!(issues.iter().all(|i| !i.message.is_empty()));
        assert!(config.errors().is_empty(), "{:?}", config.errors());

        // EasyConnect 模式未填写账号时必须报 username 错误
        config.campus_vpn.protocol = CampusVpnProtocol::EasyConnect;
        let issues = config.validate();
        assert!(issues.iter().any(|i| i.field == "campusVpn.username"));
        assert!(issues.iter().all(|i| !i.message.is_empty()));
    }

    #[test]
    fn configured_config_can_connect() {
        let mut config = AppConfig::default();
        config.campus_vpn.username = "21300000000".into();
        config.subscription.enabled = true;
        config.subscription.url = "https://example.com/sub".into();
        assert!(config.can_connect(), "{:?}", config.errors());
    }

    #[test]
    fn rejects_bad_subscription_url() {
        let mut config = AppConfig::default();
        config.campus_vpn.username = "u".into();
        config.campus_vpn.enabled = false;
        config.subscription.enabled = true;
        config.subscription.url = "ftp://x".into();
        let errors = config.errors();
        assert!(errors.iter().any(|e| e.field == "subscription.url"));
    }

    #[test]
    fn duplicate_ports_rejected() {
        let mut config = AppConfig::default();
        config.engine.controller_port = config.engine.mixed_port;
        let errors = config.errors();
        assert!(errors.iter().any(|e| e.field == "engine.mixedPort"));
    }

    #[test]
    fn campus_port_must_be_separate_in_both_modes() {
        let mut config = AppConfig::default();
        let core_ports = [config.engine.mixed_port, config.engine.controller_port];
        for managed in [true, false] {
            config.campus_vpn.managed = managed;
            for port in core_ports {
                config.campus_vpn.socks_port = port;
                assert!(config
                    .errors()
                    .iter()
                    .any(|e| e.field == "campusVpn.socksPort"));
            }
        }
        config.campus_vpn.enabled = false;
        assert!(!config
            .errors()
            .iter()
            .any(|e| e.field == "campusVpn.socksPort"));
    }

    #[test]
    fn explicit_campus_socks_reuse_requires_no_login_fields() {
        let mut config = AppConfig::default();
        config.subscription.enabled = false;
        config.campus_vpn.managed = false;
        config.campus_vpn.username.clear();
        config.campus_vpn.server.clear();
        config.campus_vpn.password_ref = None;
        assert!(config.errors().is_empty());

        config.campus_vpn.managed = true;
        assert!(config
            .errors()
            .iter()
            .any(|e| e.field == "campusVpn.server"));

        config.campus_vpn.protocol = CampusVpnProtocol::EasyConnect;
        for field in [
            "campusVpn.username",
            "campusVpn.server",
            "campusVpn.password",
        ] {
            assert!(config.errors().iter().any(|e| e.field == field));
        }
    }

    #[test]
    fn control_hosts_cover_fudan_sso_and_gateways_when_enabled() {
        let mut vpn = CampusVpnConfig::default();
        assert_eq!(
            vpn.control_hosts(),
            vec![
                "id.fudan.edu.cn",
                "stuvpn.fudan.edu.cn",
                "uis.fudan.edu.cn",
                "vpn.fudan.edu.cn",
            ]
        );
        vpn.managed = false;
        vpn.protocol = CampusVpnProtocol::EasyConnect;
        vpn.server = "stuvpn.fudan.edu.cn".into();
        assert!(vpn
            .control_hosts()
            .contains(&"uis.fudan.edu.cn".to_string()));
        assert!(vpn.control_hosts().contains(&"id.fudan.edu.cn".to_string()));
        vpn.server = "vpn.example.test".into();
        assert_eq!(vpn.control_hosts(), vec!["vpn.example.test"]);
        vpn.enabled = false;
        assert!(vpn.control_hosts().is_empty());
    }

    fn tongji_vpn() -> CampusVpnConfig {
        CampusVpnConfig {
            protocol: CampusVpnProtocol::MotionPro,
            server: "vpn.tongji.cn".into(),
            username: "2150000".into(),
            ..Default::default()
        }
    }

    fn tongji_atrust() -> CampusVpnConfig {
        CampusVpnConfig {
            server: "vpn2.tongji.edu.cn".into(),
            ..Default::default()
        }
    }

    #[test]
    fn tongji_gateway_keeps_its_own_sign_in_hosts_direct() {
        for (vpn, hosts) in [
            // MotionPro 直接向网关提交账号密码，统一认证网站照常走隧道。
            (tongji_vpn(), vec!["vpn.tongji.cn"]),
            (
                tongji_atrust(),
                vec!["iam.tongji.edu.cn", "vpn2.tongji.edu.cn"],
            ),
        ] {
            assert_eq!(vpn.school(), School::Tongji);
            assert_eq!(vpn.control_hosts(), hosts);
            let config = AppConfig {
                campus_vpn: vpn,
                ..Default::default()
            };
            assert!(config.errors().is_empty(), "{:?}", config.errors());
        }
    }

    #[test]
    fn motionpro_needs_an_account_and_a_gateway_name() {
        let fields = |vpn: CampusVpnConfig| -> Vec<String> {
            let config = AppConfig {
                campus_vpn: vpn,
                ..Default::default()
            };
            config
                .errors()
                .into_iter()
                .map(|issue| issue.field)
                .collect()
        };
        let mut vpn = tongji_vpn();
        vpn.username = " ".into();
        assert_eq!(fields(vpn), ["campusVpn.username"]);
        // 证书按域名校验，不能填 IP。
        for (server, port) in [("", 443), ("202.120.189.34", 443), ("vpn.tongji.cn", 0)] {
            let mut vpn = tongji_vpn();
            vpn.server = server.into();
            vpn.port = port;
            assert_eq!(fields(vpn), ["campusVpn.server"], "{server}:{port}");
        }
    }

    #[test]
    fn a_password_is_only_used_for_the_gateway_it_was_saved_for() {
        let mut vpn = tongji_vpn();
        vpn.server = " VPN.Tongji.cn ".into();
        assert_eq!(vpn.password_key(), "campus_vpn.motionpro:vpn.tongji.cn");
        vpn.server = "vpn.example.edu".into();
        assert_eq!(vpn.password_key(), "campus_vpn.motionpro:vpn.example.edu");
        // 旧版协议沿用原来的键，已保存的密码继续有效。
        vpn.protocol = CampusVpnProtocol::EasyConnect;
        assert_eq!(vpn.password_key(), secret_keys::CAMPUS_PASSWORD);
        vpn.password_ref = Some("custom".into());
        assert_eq!(vpn.password_key(), "custom");
    }

    #[test]
    fn gateway_routes_apply_to_bridged_gateways_outside_fudan() {
        assert!(!CampusVpnConfig::default().uses_gateway_routes());
        assert!(tongji_vpn().uses_gateway_routes());
        let mut vpn = tongji_atrust();
        assert!(vpn.uses_gateway_routes());
        vpn.server = "atrust.shu.edu.cn".into();
        assert!(vpn.uses_gateway_routes());
        vpn.managed = false;
        assert!(!vpn.uses_gateway_routes());
        vpn.managed = true;
        vpn.protocol = CampusVpnProtocol::EasyConnect;
        assert!(!vpn.uses_gateway_routes());
        vpn = tongji_vpn();
        vpn.enabled = false;
        assert!(!vpn.uses_gateway_routes());
    }

    #[test]
    fn known_gateways_are_resolved_with_public_dns() {
        for vpn in [CampusVpnConfig::default(), tongji_vpn(), tongji_atrust()] {
            assert_eq!(
                vpn.gateway_dns(),
                Some(defaults::GATEWAY_PUBLIC_DNS),
                "{}",
                vpn.server
            );
        }
        let mut vpn = CampusVpnConfig::default();
        // 未单独核对过的网关沿用系统解析，其域名可能只在内网可见。
        for server in ["vpn.example.test", "other.fudan.edu.cn"] {
            vpn.server = server.into();
            assert_eq!(vpn.gateway_dns(), None, "{server}");
        }
        vpn.server = defaults::ATRUST_SERVER.into();
        vpn.managed = false;
        assert_eq!(vpn.gateway_dns(), None);
    }

    /// 0.3.0 保存的同济配置。
    fn tongji_config_v3() -> serde_json::Value {
        let mut value = serde_json::to_value(AppConfig {
            campus_vpn: CampusVpnConfig {
                server: " VPN2.tongji.edu.cn".into(),
                port: 4433,
                username: "21300000000".into(),
                server_ip_override: Some("202.120.188.205".into()),
                custom_proxy_domains: vec!["lab.example.net".into()],
                ..Default::default()
            },
            ..Default::default()
        })
        .expect("serialize");
        value["version"] = serde_json::json!(3);
        value
    }

    #[test]
    fn saved_tongji_atrust_settings_move_to_motionpro() {
        let vpn = AppConfig::migrate_json(tongji_config_v3())
            .expect("migrate")
            .campus_vpn;
        assert_eq!(vpn.protocol, CampusVpnProtocol::MotionPro);
        assert_eq!((vpn.server.as_str(), vpn.port), ("vpn.tongji.cn", 443));
        assert_eq!(vpn.server_ip_override, None);
        // aTrust 不使用账号，留下的可能是另一所学校的，不能提交给新网关。
        assert_eq!(vpn.username, "");
        assert_eq!(vpn.custom_proxy_domains, ["lab.example.net"]);
    }

    #[test]
    fn only_managed_tongji_atrust_settings_are_moved() {
        let untouched = |value: serde_json::Value| {
            let before = value["campusVpn"].clone();
            let after = AppConfig::migrate_json(value).expect("migrate").campus_vpn;
            assert_eq!(serde_json::to_value(after).unwrap(), before);
        };
        // 用户在新版本里重新选回 aTrust。
        let mut value = tongji_config_v3();
        value["version"] = serde_json::json!(CONFIG_VERSION);
        untouched(value);
        // 复用模式下网关由用户自己的客户端决定。
        let mut value = tongji_config_v3();
        value["campusVpn"]["managed"] = serde_json::json!(false);
        untouched(value);
        for server in ["vpn.fudan.edu.cn", "atrust.example.edu"] {
            let mut value = tongji_config_v3();
            value["campusVpn"]["server"] = serde_json::json!(server);
            untouched(value);
        }
    }

    #[test]
    fn a_version_3_file_without_a_protocol_keeps_the_default() {
        let json = serde_json::json!({"version": 3, "campusVpn": {"username": "u"}});
        let migrated = AppConfig::migrate_json(json).expect("migrate");
        assert_eq!(migrated.campus_vpn.protocol, CampusVpnProtocol::ATrust);
    }

    #[test]
    fn missing_credentials_message_does_not_name_a_school() {
        let mut config = AppConfig::default();
        config.campus_vpn.protocol = CampusVpnProtocol::EasyConnect;
        config.campus_vpn.password_ref = None;
        for issue in config.errors() {
            assert!(!issue.message.contains("复旦"), "{}", issue.message);
        }
    }

    #[test]
    fn validates_one_loopback_port_forward_without_collisions() {
        let mut config = AppConfig::default();
        config.campus_vpn.username = "u".into();
        config.campus_vpn.port_forwarding = Some(CampusPortForward {
            protocol: PortForwardProtocol::Tcp,
            bind_address: "127.0.0.1:9898".into(),
            remote_address: "10.10.98.98:80".into(),
        });
        assert!(config.errors().is_empty(), "{:?}", config.errors());

        config.campus_vpn.port_forwarding = Some(CampusPortForward {
            protocol: PortForwardProtocol::Udp,
            bind_address: "0.0.0.0:9898".into(),
            remote_address: "10.10.98.98".into(),
        });
        let errors = config.errors();
        assert!(errors
            .iter()
            .any(|issue| issue.field == "campusVpn.portForwarding.bindAddress"));
        assert!(errors
            .iter()
            .any(|issue| issue.field == "campusVpn.portForwarding.remoteAddress"));

        config.campus_vpn.port_forwarding = Some(CampusPortForward {
            protocol: PortForwardProtocol::Tcp,
            bind_address: "127.0.0.1:7897".into(),
            remote_address: "10.10.98.98:80".into(),
        });
        assert!(config
            .errors()
            .iter()
            .any(|issue| { issue.field == "campusVpn.portForwarding.bindAddress" }));
    }

    #[test]
    fn managed_forward_accepts_only_the_sidecars_ipv4_target_format() {
        let mut forward = CampusPortForward {
            protocol: PortForwardProtocol::Tcp,
            bind_address: " [::1]:9898 ".into(),
            remote_address: " 192.0.2.10:22 ".into(),
        };
        assert_eq!(forward.bind_port(), Some(9898));
        assert_eq!(
            forward.remote_endpoint().unwrap().to_string(),
            "192.0.2.10:22"
        );
        for bad in [
            "server.school.test:22",
            "[2001:db8::1]:22",
            "192.0.2.10:0",
            "0.0.0.0:22",
        ] {
            forward.remote_address = bad.into();
            assert!(forward.remote_endpoint().is_none(), "{bad}");
        }
    }

    #[test]
    fn migrates_old_probe_targets_to_include_ping() {
        let mut value = serde_json::to_value(AppConfig::default()).expect("serialize");
        // 模拟旧版本配置：删除 Ping 目标、删除 nodeSelection 字段
        value["campusVpn"]["probeTargets"] = serde_json::json!([
            {"name": "校内镜像站", "host": "10.176.52.2", "port": 443, "protocol": "tcp", "weight": 100, "timeoutMs": 1500}
        ]);
        value
            .as_object_mut()
            .expect("object")
            .remove("nodeSelection");
        let config = AppConfig::migrate_json(value).expect("migrate");
        assert!(config
            .campus_vpn
            .probe_targets
            .iter()
            .any(|target| target.protocol == ProbeProtocol::Icmp
                && target.host == defaults::CAMPUS_PING_TARGET));
        // 用户自定义的探针保留
        assert!(config
            .campus_vpn
            .probe_targets
            .iter()
            .any(|target| target.host == "10.176.52.2"));
    }

    #[test]
    fn json_roundtrip() {
        let mut config = AppConfig::default();
        config.campus_vpn.username = "tester".into();
        let json = serde_json::to_value(&config).expect("serialize");
        let restored = AppConfig::migrate_json(json).expect("migrate");
        assert_eq!(config, restored);
    }

    #[test]
    fn update_config_defaults_and_skip_version() {
        let config = AppConfig::default();
        assert!(config.update.auto_check, "默认应在启动时检查更新");
        assert!(config.update.skipped_version.is_none());

        // 旧配置缺少 update 段时按默认值迁移（自动检查开启）。
        let migrated = AppConfig::migrate_json(serde_json::json!({"version": 0})).expect("migrate");
        assert!(migrated.update.auto_check);
        assert!(migrated.update.skipped_version.is_none());

        // 显式关闭 / 忽略某版本应能往返序列化。
        let mut config = AppConfig::default();
        config.update.auto_check = false;
        config.update.skipped_version = Some("0.1.12".into());
        let restored = AppConfig::migrate_json(serde_json::to_value(&config).expect("serialize"))
            .expect("migrate");
        assert!(!restored.update.auto_check);
        assert_eq!(restored.update.skipped_version.as_deref(), Some("0.1.12"));
    }

    #[test]
    fn campus_vpn_proxy_all_default_and_override() {
        // 默认开启校园 VPN 默认路由：RVPN 未收录的域名（如旦挞静态资源）也走隧道，
        // 避免其被判定为直连后又被 TUN 抓回、最终校内 DNS 解析失败。
        assert!(CampusVpnConfig::default().proxy_all);
        // 旧配置缺少该字段时按默认值（开启）迁移。
        let json = serde_json::json!({"version": 0, "campusVpn": {"username": "u"}});
        let migrated = AppConfig::migrate_json(json).expect("migrate");
        assert!(migrated.campus_vpn.proxy_all);
        // 用户显式关闭时尊重配置。
        let mut config = AppConfig::default();
        config.campus_vpn.proxy_all = false;
        let restored = AppConfig::migrate_json(serde_json::to_value(&config).expect("serialize"))
            .expect("migrate");
        assert!(!restored.campus_vpn.proxy_all);
    }

    #[test]
    fn migrates_v0_json() {
        let json = serde_json::json!({
            "version": 0,
            "campusVpn": {"username": "old-user"}
        });
        let config = AppConfig::migrate_json(json).expect("migrate");
        assert_eq!(config.version, CONFIG_VERSION);
        assert_eq!(config.campus_vpn.username, "old-user");
        assert_eq!(config.engine.mixed_port, defaults::MIXED_PORT);
    }

    #[test]
    fn rejects_future_version() {
        let json = serde_json::json!({"version": CONFIG_VERSION + 1});
        assert!(AppConfig::migrate_json(json).is_err());
    }

    #[test]
    fn language_accepts_both_kebab_and_bcp47_casing() {
        let en_bcp: UiConfig =
            serde_json::from_value(serde_json::json!({ "language": "en-US" })).expect("en-US");
        let en_kebab: UiConfig =
            serde_json::from_value(serde_json::json!({ "language": "en-us" })).expect("en-us");
        let zh_bcp: UiConfig =
            serde_json::from_value(serde_json::json!({ "language": "zh-CN" })).expect("zh-CN");
        assert_eq!(en_bcp.language, Language::EnUs);
        assert_eq!(en_kebab.language, Language::EnUs);
        assert_eq!(zh_bcp.language, Language::ZhCn);
    }

    #[test]
    fn watermelon_is_default_but_explicit_presets_survive() {
        let ui: UiConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(ui.theme_preset, ThemePreset::Watermelon);
        for id in [
            "watermelon",
            "claude",
            "cobalt",
            "emerald",
            "violet",
            "mono",
        ] {
            let json = serde_json::json!({ "themePreset": id, "theme": "light" });
            let config: UiConfig = serde_json::from_value(json).unwrap();
            assert_eq!(config.theme, Theme::Light);
            assert_eq!(serde_json::to_value(config).unwrap()["themePreset"], id);
        }
    }

    #[test]
    fn migrates_single_subscription_into_profiles_list() {
        let json = serde_json::json!({
            "version": CONFIG_VERSION,
            "subscription": {
                "enabled": true,
                "name": "主机场",
                "url": "https://example.com/sub?token=abc",
                "proxyCount": 42
            }
        });
        let migrated = AppConfig::migrate_json(json).expect("migrate");
        assert_eq!(migrated.subscription.profiles.len(), 1);
        assert_eq!(
            migrated.subscription.active_id.as_deref(),
            Some(migrated.subscription.profiles[0].id.as_str())
        );
        assert_eq!(migrated.subscription.profiles[0].name, "主机场");
        assert!(migrated.ui.setup_completed);
    }
}
