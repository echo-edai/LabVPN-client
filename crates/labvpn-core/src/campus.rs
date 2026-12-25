//! 校内 VPN 所属学校，以及网关下发的分流资源。
//!
//! 学校由 VPN 服务器地址判断，不另设开关；没有单独适配的网关沿用默认规则。

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use crate::util;

/// 同济主域，内置分流规则与校内 DNS 都以它为准。
pub const TONGJI_DOMAIN: &str = "tongji.edu.cn";

/// 同济 VPN 网关使用的域名。
const TONGJI_GATEWAY_DOMAIN: &str = "tongji.cn";

/// 有专门适配的学校。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum School {
    /// 复旦大学（默认）
    Fudan,
    /// 同济大学
    Tongji,
    /// 其他网关
    Other,
}

impl School {
    /// 按 VPN 服务器地址识别学校。
    pub fn from_server(server: &str) -> Self {
        if server.trim().is_empty() {
            return Self::Fudan;
        }
        match util::registrable_domain(server).as_deref() {
            Some("fudan.edu.cn") => Self::Fudan,
            Some(TONGJI_DOMAIN | TONGJI_GATEWAY_DOMAIN) => Self::Tongji,
            _ => Self::Other,
        }
    }
}

type Network = (Ipv4Addr, u8);

/// RFC 1918 私网地址。
const PRIVATE_NETWORKS: [Network; 3] = [
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
];

/// 不会出现在校内的特殊地址；198.18.0.0/15 是核心的 Fake-IP 网段。
const RESERVED_NETWORKS: [Network; 5] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(224, 0, 0, 0), 3),
];

fn covers(outer: Network, inner: Network) -> bool {
    let mask = u32::MAX.checked_shl(32 - u32::from(outer.1)).unwrap_or(0);
    outer.1 <= inner.1 && u32::from(inner.0) & mask == u32::from(outer.0)
}

/// 网关在登录后下发的内网资源。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CampusRoutes {
    /// 域名，匹配自身与全部子域
    pub domains: Vec<String>,
    /// IPv4 网段
    pub cidrs: Vec<String>,
}

impl CampusRoutes {
    /// 最多采用的条件数，避免异常数据拖慢核心匹配。
    pub const LIMIT: usize = 4096;

    /// 转换为规则集条件。无效、保留或宽到会带走公网流量的条目不采用。
    pub fn matchers(&self) -> Vec<String> {
        let mut domains: Vec<String> = self
            .domains
            .iter()
            .map(|domain| util::normalize_domain(domain))
            .map(|domain| {
                domain
                    .trim_start_matches("*.")
                    .trim_start_matches('.')
                    .to_string()
            })
            // 公共后缀（如 edu.cn）不是某个学校的资源。
            .filter(|domain| util::registrable_domain(domain).is_some())
            .collect();
        domains.sort();
        domains.dedup();

        let mut networks = self.networks();
        networks.sort();
        networks.dedup();

        let domains = domains
            .into_iter()
            .map(|domain| format!("DOMAIN-SUFFIX,{domain}"));
        let networks = networks
            .into_iter()
            .map(|(address, prefix)| format!("IP-CIDR,{address}/{prefix}"));
        domains.chain(networks).take(Self::LIMIT).collect()
    }

    fn networks(&self) -> Vec<Network> {
        let networks: Vec<Network> = self
            .cidrs
            .iter()
            .filter_map(|cidr| util::parse_cidr_v4(cidr))
            .collect();
        // 网关要求代理全部流量时只保留私网，公网仍由其他规则分流。
        if networks.iter().any(|network| network.1 < 8) {
            return PRIVATE_NETWORKS
                .into_iter()
                .flat_map(|private| {
                    networks.iter().filter_map(move |network| {
                        if covers(*network, private) {
                            Some(private)
                        } else {
                            covers(private, *network).then_some(*network)
                        }
                    })
                })
                .collect();
        }
        networks
            .into_iter()
            .filter(|network| !RESERVED_NETWORKS.iter().any(|item| covers(*item, *network)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn school_follows_the_gateway_host() {
        for (server, expected) in [
            ("", School::Fudan),
            ("vpn.fudan.edu.cn", School::Fudan),
            (" STUVPN.FUDAN.EDU.CN. ", School::Fudan),
            ("fudan.edu.cn", School::Fudan),
            ("vpn2.tongji.edu.cn", School::Tongji),
            ("VPN2.Tongji.edu.cn", School::Tongji),
            ("tongji.edu.cn", School::Tongji),
            ("vpn.tongji.cn", School::Tongji),
            ("VPN.Tongji.cn.", School::Tongji),
            ("nottongji.edu.cn", School::Other),
            ("nottongji.cn", School::Other),
            ("vpn.tongji.cn.example.org", School::Other),
            ("tongji.edu.cn.example.org", School::Other),
            ("atrust.shu.edu.cn", School::Other),
            ("202.120.188.205", School::Other),
        ] {
            assert_eq!(School::from_server(server), expected, "{server:?}");
        }
    }

    fn routes(domains: &[&str], cidrs: &[&str]) -> CampusRoutes {
        CampusRoutes {
            domains: domains.iter().map(|value| value.to_string()).collect(),
            cidrs: cidrs.iter().map(|value| value.to_string()).collect(),
        }
    }

    #[test]
    fn gateway_resources_become_rule_conditions() {
        let matchers = routes(
            &[".tongji.edu.cn", "Lib.Example.com", "*.lab.example.com"],
            &["192.168.30.0/24", "10.9.0.10/31", "202.120.188.9/32"],
        )
        .matchers();
        assert_eq!(
            matchers,
            [
                "DOMAIN-SUFFIX,lab.example.com",
                "DOMAIN-SUFFIX,lib.example.com",
                "DOMAIN-SUFFIX,tongji.edu.cn",
                "IP-CIDR,10.9.0.10/31",
                "IP-CIDR,192.168.30.0/24",
                "IP-CIDR,202.120.188.9/32",
            ]
        );
    }

    #[test]
    fn unusable_or_overly_broad_domains_are_dropped() {
        assert!(routes(
            &[
                "",
                ".",
                "*",
                "cn",
                ".cn",
                "edu.cn",
                ".com.cn",
                "com",
                "localhost",
                "a,b.example.com",
                "x.example.com\nMATCH,DIRECT",
                "api.*.example.com",
            ],
            &["", "not-a-cidr", "10.0.0.0/33", "2001:da8::/32"],
        )
        .matchers()
        .is_empty());
    }

    #[test]
    fn reserved_networks_never_enter_the_tunnel() {
        assert!(routes(
            &[],
            &[
                "0.0.0.0/8",
                "127.0.0.0/8",
                "169.254.0.0/16",
                "198.18.0.0/16",
                "224.0.0.0/8",
                "255.255.255.255/32",
            ],
        )
        .matchers()
        .is_empty());
    }

    #[test]
    fn a_route_everything_policy_only_keeps_private_networks() {
        // 0.0.0.0/0 去掉隧道节点后会裂成一串网段，公网部分不能留下。
        let matchers = routes(
            &[],
            &[
                "0.0.0.0/1",
                "128.0.0.0/2",
                "192.0.0.0/5",
                "202.0.0.0/8",
                "202.120.188.204/32",
            ],
        )
        .matchers();
        assert_eq!(
            matchers,
            [
                "IP-CIDR,10.0.0.0/8",
                "IP-CIDR,172.16.0.0/12",
                "IP-CIDR,192.168.0.0/16",
            ]
        );
    }

    #[test]
    fn repeated_and_excessive_resources_are_bounded() {
        let repeated = routes(&["a.example.com", ".A.example.com"], &["10.1.0.0/16"; 3]);
        assert_eq!(repeated.matchers().len(), 2);

        let many: Vec<String> = (0..CampusRoutes::LIMIT + 10)
            .map(|index| format!("host{index}.example.com"))
            .collect();
        let bounded = CampusRoutes {
            domains: many,
            cidrs: Vec::new(),
        };
        assert_eq!(bounded.matchers().len(), CampusRoutes::LIMIT);
    }
}
