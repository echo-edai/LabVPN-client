//! mihomo 连接日志分类（纯逻辑）。
//!
//! 把核心连接日志（`[TCP]/[UDP]/[ICMP] ... using ...`）归类成日志页的四个分类：
//!
//! - **外网连接**：走 `🚀 代理` 组（订阅节点）
//! - **校园网连接**：走 `🎓 校内` 组（fdu-connect RVPN）
//! - **直连**：实际出口为 `DIRECT`，也包含代理组选择直连的情况
//! - **SSH 连接**：目标端口 22 / 进程名为 ssh / mihomo `🖥 SSH-*` 出站
//!
//! 分类优先级：SSH > 直连 > 校园网 > 代理。这样「ssh 到校内主机」会出现在 SSH 页，
//! 方便单独排查 SSH 场景；普通校内流量仍在校园网页。

use serde::{Deserialize, Serialize};

use crate::rules::custom::ALLOWED_TYPES;

/// 连接日志分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnCategory {
    /// 外网连接（代理节点）
    Proxy,
    /// 校园网连接（校内 VPN）
    Campus,
    /// 直连
    Direct,
    /// SSH 连接
    Ssh,
}

impl ConnCategory {
    /// 写入日志 `source` 字段的稳定标识。
    pub fn source(self) -> &'static str {
        match self {
            Self::Proxy => "conn-proxy",
            Self::Campus => "conn-campus",
            Self::Direct => "conn-direct",
            Self::Ssh => "conn-ssh",
        }
    }
}

/// 核心对一条连接的实际分流结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRoute {
    /// 命中的规则，写法与配置一致；全局、直连模式不看规则，为空
    pub rule: String,
    /// 从规则指向的代理组到实际出口；目标没连上时只知道第一项
    pub chain: Vec<String>,
    /// 目标没连上的原因
    pub error: Option<String>,
}

/// 从核心日志读出来源为 `source`（`地址:端口`）的连接走了哪条规则。
pub fn route_of(message: &str, source: &str) -> Option<LiveRoute> {
    let (before, after) = message.split_once(source)?;
    if after.starts_with(|next: char| next.is_ascii_digit()) {
        return None;
    }
    let (_, before) = before.split_once("] ")?;
    // 来源后面可能跟着进程名，其中会有空格，所以从箭头切分。
    let (_, after) = after.split_once(" --> ")?;

    if let Some(dial) = before.trim_end().strip_prefix("dial ") {
        let (outbound, rule) = match dial.split_once(" (match ") {
            Some((outbound, rule)) => {
                let (kind, payload) = rule.strip_suffix(')')?.split_once('/')?;
                (outbound, rule_text(kind, payload))
            }
            None => (dial, String::new()),
        };
        let (_, reason) = after.split_once(" error: ")?;
        return Some(LiveRoute {
            rule,
            chain: vec![outbound.to_string()],
            error: Some(reason.to_string()),
        });
    }

    let (target, exit) = after.rsplit_once(" using ")?;
    let rule = match target.split_once(" match ") {
        Some((_, rule)) => {
            let (kind, payload) = rule.split_once('(').unwrap_or((rule, ")"));
            rule_text(kind, payload.strip_suffix(')')?)
        }
        None => String::new(),
    };
    // 经过代理组时写作 `组[节点]`；节点名里可以有方括号，组名没有。
    let chain = match exit.split_once('[') {
        Some((group, node)) => vec![group.to_string(), node.strip_suffix(']')?.to_string()],
        None => vec![exit.to_string()],
    };
    Some(LiveRoute {
        rule,
        chain,
        error: None,
    })
}

/// 把核心接口里的规则类型换回配置写法，如 `DomainSuffix` 得到 `DOMAIN-SUFFIX`。
pub fn rule_text(kind: &str, payload: &str) -> String {
    let kind = ALLOWED_TYPES
        .iter()
        .find(|written| written.replace('-', "").eq_ignore_ascii_case(kind))
        .unwrap_or(&kind);
    if payload.is_empty() {
        kind.to_string()
    } else {
        format!("{kind},{payload}")
    }
}

/// 先过滤再写盘。核心的 provider、测速及拨号错误可能带有订阅 URL 和真实服务器。
pub fn for_log(line: &str) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    if is_connection_line(line) && line.contains("-->") {
        // 保留诊断所需的访问目标和分流组，去掉拨号详情与可能包含地址的节点名。
        if let Some((route, _)) = line.split_once(" error: ") {
            if !route.contains("://") {
                return Some(Cow::Owned(format!("{route} error: connection failed")));
            }
        } else if let Some((route, exit)) = line.split_once(" using ") {
            if !route.contains("://") {
                if let Some((group, member)) = exit.split_once('[') {
                    if !matches!(member.trim_end_matches('"'), "DIRECT]" | "🏫 校内 VPN]") {
                        return Some(Cow::Owned(format!("{route} using {group}")));
                    }
                }
                return Some(Cow::Borrowed(line));
            }
        }
    }
    // 非流量日志只保留已知状态，避免将核心原始报错复制到日志与诊断包。
    for marker in [
        "Start TUN listening error",
        "configure tun interface",
        "interface not found",
        "address already in use",
        "permission denied",
        "Parse config error",
        "Initial configuration complete",
        "Mixed(http+socks) proxy listening",
        "RESTful API listening",
        "TUN adapter listening",
        "Start initial provider",
    ] {
        if line.contains(marker) {
            return Some(Cow::Borrowed(marker));
        }
    }
    if line.contains("level=error") || line.contains("level=fatal") {
        return Some(Cow::Borrowed(
            "level=error 核心操作失败 / Core operation failed",
        ));
    }
    if line.contains("level=warning") {
        return Some(Cow::Borrowed("level=warning 核心警告 / Core warning"));
    }
    None
}

/// 是否为连接日志行（TCP/UDP/ICMP）。
pub fn is_connection_line(line: &str) -> bool {
    line.contains("[TCP]") || line.contains("[UDP]") || line.contains("[ICMP]")
}

/// 分类一条 mihomo 连接日志；不是连接日志时返回 `None`。
pub fn classify(line: &str) -> Option<ConnCategory> {
    if !is_connection_line(line) {
        return None;
    }
    if is_ssh(line) {
        return Some(ConnCategory::Ssh);
    }
    if line.rsplit_once(" using ").is_some_and(|(_, route)| {
        let route = route.trim_end().trim_end_matches('"');
        route == "DIRECT" || route.ends_with("[DIRECT]")
    }) {
        return Some(ConnCategory::Direct);
    }
    if line.contains("🎓 校内") || line.contains("[🏫 校内 VPN]") {
        return Some(ConnCategory::Campus);
    }
    if line.contains("🚀 代理") {
        return Some(ConnCategory::Proxy);
    }
    // 其他命名策略组（用户自定义）按代理处理
    line.contains("using ").then_some(ConnCategory::Proxy)
}

/// 判断是否 SSH 相关连接。
fn is_ssh(line: &str) -> bool {
    if line.contains("(ssh)") || line.contains("🖥 SSH") {
        return true;
    }
    // 解析 `--> host:port` 中的端口是否为 22
    let Some((_, rest)) = line.split_once("-->") else {
        return false;
    };
    let target = rest.split_whitespace().next().unwrap_or("");
    matches!(target.rsplit_once(':'), Some((_, port)) if port == "22")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_preserve_routing_without_provider_secrets_or_node_addresses() {
        for line in [
            "level=error provider sub https://secret.invalid/path?token=private",
            "level=warning health check for private.invalid failed",
            "[TCP] dial 🚀 代理 127.0.0.1:123 --> target.invalid:80 error: dial tcp private.invalid",
            "[TCP] 127.0.0.1:123 --> target.invalid:80 using 🚀 代理[private.invalid]",
        ] {
            let safe = for_log(line).unwrap();
            assert!(!safe.contains("private") && !safe.contains("secret"));
            assert_eq!(classify(&safe),classify(line));
            assert_eq!(for_log(&safe).as_deref(), Some(safe.as_ref()));
        }
        assert_eq!(
            for_log("Start TUN listening error: details").as_deref(),
            Some("Start TUN listening error")
        );
    }

    #[test]
    fn classifies_proxy_connection() {
        let line = r#"time="2026-10-27T16:02:24.422810000+08:00" level=warning msg="[TCP] dial 🚀 代理 (match GeoSite(geolocation-!cn)) 198.18.0.1:54970(Codex (Service)) --> chatgpt.com:443 error: i/o timeout""#;
        assert_eq!(classify(line), Some(ConnCategory::Proxy));
    }

    #[test]
    fn classifies_campus_connection() {
        let line = r#"time="2026-10-27T10:39:12.388693000+08:00" level=info msg="[TCP] 198.18.0.1:54481(Browser Helper) --> 10.134.142.226:9090 match RuleSet(FDUIP) using 🎓 校内[🏫 校内 VPN]""#;
        assert_eq!(classify(line), Some(ConnCategory::Campus));
    }

    #[test]
    fn classifies_direct_connection() {
        let line = r#"time="2026-10-27T16:02:24.429423000+08:00" level=info msg="[TCP] 198.18.0.1:54972(WeChat) --> szextshort.weixin.qq.com:80 match RuleSet(ChinaDomainFallback) using DIRECT""#;
        assert_eq!(classify(line), Some(ConnCategory::Direct));
    }

    #[test]
    fn effective_direct_wins_over_group() {
        for group in ["🎓 校内", "🚀 代理", "🐟 漏网之鱼"] {
            let prefix = "[TCP] 127.0.0.1:45000 --> example.test:443 match Match";
            assert_eq!(
                classify(&format!("{prefix} using {group}[DIRECT]\"")),
                Some(ConnCategory::Direct)
            );
        }
        let via_node =
            "[TCP] 127.0.0.1:45000 --> example.test:443 match Match using 🚀 代理[node[DIRECT]]";
        assert_eq!(classify(via_node), Some(ConnCategory::Proxy));
    }

    #[test]
    fn ssh_wins_over_route_category() {
        let campus_ssh = r#"msg="[TCP] 198.18.0.1:54366(ssh) --> 10.134.142.145:22 match RuleSet(FDUIP) using 🎓 校内[🏫 校内 VPN]""#;
        assert_eq!(classify(campus_ssh), Some(ConnCategory::Ssh));
        let port_22 = r#"msg="[TCP] 198.18.0.1:50000(code) --> 10.134.142.226:22 match Match using 🚀 代理[node]""#;
        assert_eq!(classify(port_22), Some(ConnCategory::Ssh));
        let ssh_outbound = r#"msg="[TCP] 198.18.0.1:50001(curl) --> 203.0.113.9:22 match Match using 🖥 SSH-203.0.113.9""#;
        assert_eq!(classify(ssh_outbound), Some(ConnCategory::Ssh));
    }

    #[test]
    fn ignores_non_connection_lines() {
        assert_eq!(classify("Start initial configuration in progress"), None);
        assert_eq!(classify("[TUN] Tun adapter listening at: utun11"), None);
    }

    fn route(rule: &str, chain: &[&str], error: Option<&str>) -> Option<LiveRoute> {
        Some(LiveRoute {
            rule: rule.to_string(),
            chain: chain.iter().map(|name| name.to_string()).collect(),
            error: error.map(str::to_string),
        })
    }

    #[test]
    fn reads_where_an_open_connection_goes() {
        let via_group = "[TCP] 127.0.0.1:62619(labvpn) --> www.fudan.edu.cn:443 match RuleSet(FDUDomain) using 🎓 校内[🏫 校内 VPN]";
        assert_eq!(
            route_of(via_group, "127.0.0.1:62619"),
            route("RULE-SET,FDUDomain", &["🎓 校内", "🏫 校内 VPN"], None)
        );
        let direct = "[TCP] 127.0.0.1:62621 --> 10.0.0.1:22 match IPCIDR(10.0.0.0/8) using DIRECT";
        assert_eq!(
            route_of(direct, "127.0.0.1:62621"),
            route("IP-CIDR,10.0.0.0/8", &["DIRECT"], None)
        );
        let fallback =
            "[TCP] 127.0.0.1:62622 --> example.org:443 match Match using 🐟 漏网之鱼[[HK] 01]";
        assert_eq!(
            route_of(fallback, "127.0.0.1:62622"),
            route("MATCH", &["🐟 漏网之鱼", "[HK] 01"], None)
        );
    }

    #[test]
    fn reads_the_rule_of_a_target_that_cannot_be_reached() {
        let campus = "[TCP] dial 🎓 校内 (match IPCIDR/10.0.0.0/8) 127.0.0.1:62633(labvpn) --> 10.1.2.3:443 error: 127.0.0.1:11080 connect error: connection refused";
        assert_eq!(
            route_of(campus, "127.0.0.1:62633"),
            route(
                "IP-CIDR,10.0.0.0/8",
                &["🎓 校内"],
                Some("127.0.0.1:11080 connect error: connection refused")
            )
        );
        let fallback = "[TCP] dial 🐟 漏网之鱼 (match Match/) 127.0.0.1:62634 --> example.org:443 error: i/o timeout";
        assert_eq!(
            route_of(fallback, "127.0.0.1:62634"),
            route("MATCH", &["🐟 漏网之鱼"], Some("i/o timeout"))
        );
    }

    #[test]
    fn global_and_direct_modes_have_no_rule() {
        let global = "[TCP] 127.0.0.1:63456 --> example.org:443 using GLOBAL";
        assert_eq!(
            route_of(global, "127.0.0.1:63456"),
            route("", &["GLOBAL"], None)
        );
        let failed =
            "[TCP] dial DIRECT 127.0.0.1:63467 --> example.org:443 error: connection refused";
        assert_eq!(
            route_of(failed, "127.0.0.1:63467"),
            route("", &["DIRECT"], Some("connection refused"))
        );
    }

    #[test]
    fn ignores_connections_from_other_sources() {
        let line = "[TCP] 127.0.0.1:62613 --> example.org:443 match Match using DIRECT";
        assert!(route_of(line, "127.0.0.1:62613").is_some());
        for source in ["127.0.0.1:6261", "127.0.0.1:62614"] {
            assert_eq!(route_of(line, source), None);
        }
        assert_eq!(
            route_of("Start initial configuration", "127.0.0.1:62613"),
            None
        );
    }

    #[test]
    fn rules_read_like_the_configuration() {
        for (kind, payload, text) in [
            ("Domain", "a.example.com", "DOMAIN,a.example.com"),
            ("DomainSuffix", "example.com", "DOMAIN-SUFFIX,example.com"),
            ("DomainKeyword", "exam", "DOMAIN-KEYWORD,exam"),
            ("IPCIDR", "10.0.0.0/8", "IP-CIDR,10.0.0.0/8"),
            ("GeoIP", "CN", "GEOIP,CN"),
            ("GeoSite", "cn", "GEOSITE,cn"),
            ("ProcessName", "ssh", "PROCESS-NAME,ssh"),
            ("RuleSet", "MetaCn", "RULE-SET,MetaCn"),
            ("Match", "", "MATCH"),
            ("DstPort", "22", "DstPort,22"),
            ("", "", ""),
        ] {
            assert_eq!(rule_text(kind, payload), text);
        }
    }

    #[test]
    fn sources_are_stable() {
        assert_eq!(ConnCategory::Proxy.source(), "conn-proxy");
        assert_eq!(ConnCategory::Campus.source(), "conn-campus");
        assert_eq!(ConnCategory::Direct.source(), "conn-direct");
        assert_eq!(ConnCategory::Ssh.source(), "conn-ssh");
    }
}
