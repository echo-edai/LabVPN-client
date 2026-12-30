//! 一个订阅只生成一套节点名，供选择、测速和运行时 provider 共用。

use std::collections::{HashMap, HashSet};

use serde_yaml_ng::Value;

use super::PreparedSubscription;
use crate::{error::CoreResult, rules::names};

/// 节点元数据与私有代理参数分离，后者不得发送到前端或日志。
#[derive(Default)]
pub struct Catalog {
    /// 保持原顺序的（节点名，协议）。
    pub nodes: Vec<(String, String)>,
    /// 不参与路由的订阅公告。
    pub notices: Vec<String>,
    /// 需要重写订阅时强制使用处理过的本地 provider。
    pub normalized: bool,
    proxies: Vec<Value>,
}

const PREFIXES: &[&str] = &[
    "剩余流量",
    "套餐到期",
    "到期时间",
    "过期时间",
    "距离下次重置",
    "官网",
];
const WORDS: &[&str] = &["traffic", "expire", "expires"];

fn notice(name: &str) -> bool {
    let lower = name.trim_start().to_ascii_lowercase();
    PREFIXES.iter().any(|prefix| lower.starts_with(prefix))
        || WORDS.iter().any(|prefix| {
            lower
                .strip_prefix(prefix)
                .is_some_and(|tail| !tail.starts_with(|c: char| c.is_ascii_alphabetic()))
        })
}

/// mihomo 的 regexp2 支持负向前瞻，英文关键词后不能紧接英文字母。
pub fn notice_filter() -> String {
    format!(
        r"^\s*(?:{}|(?i:{})(?![A-Za-z]))",
        PREFIXES.join("|"),
        WORDS.join("|")
    )
}

impl Catalog {
    /// 只提取代理。丢弃订阅中的监听器、控制接口、规则、脚本和 DNS。
    pub fn from_profile(profile: &PreparedSubscription<'_>) -> CoreResult<Self> {
        let mut yaml: Value = serde_yaml_ng::from_str(&profile.yaml)?;
        let proxies = yaml
            .get_mut("proxies")
            .and_then(Value::as_sequence_mut)
            .map(std::mem::take)
            .unwrap_or_default();
        let has_nodes = proxies.iter().any(|p| {
            p["name"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && !notice(s))
        });
        let mut used: HashSet<_> = names::all_groups().into_iter().collect();
        used.extend(
            [
                names::DIRECT,
                names::REJECT,
                names::PROXY_FDU,
                names::PROXY_TONGJI,
                "GLOBAL",
                "COMPATIBLE",
                "PASS",
                "REJECT-DROP",
                ".",
                "..",
            ]
            .map(str::to_owned),
        );
        let mut suffix = HashMap::new();
        let mut catalog = Self::default();
        for mut proxy in proxies {
            let original = proxy["name"].as_str().unwrap_or_default();
            let base = original.trim();
            if base.is_empty() || base.chars().any(char::is_control) {
                catalog.normalized = true;
                continue;
            }
            if has_nodes && notice(base) {
                catalog.notices.push(base.to_owned());
                continue;
            }
            let mut name = base.to_owned();
            while !used.insert(name.clone()) {
                let n = suffix.entry(base.to_owned()).or_insert(0usize);
                *n += 1;
                name = format!("{base}-{n:02}");
            }
            catalog.normalized |= original != name;
            let protocol = proxy["type"]
                .as_str()
                .unwrap_or("unknown")
                .to_ascii_lowercase();
            proxy["name"] = Value::String(name.clone());
            catalog.nodes.push((name, protocol));
            catalog.proxies.push(proxy);
        }
        Ok(catalog)
    }

    /// 全部代理都在本机时，无需探测或绑定物理出口。
    pub fn only_loopback(&self) -> bool {
        self.proxies.iter().all(|proxy| {
            proxy["server"].as_str().is_some_and(|host| {
                host.eq_ignore_ascii_case("localhost")
                    || host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            })
        })
    }

    /// 唯一的本地 provider 内容。
    pub fn provider(&self) -> CoreResult<String> {
        #[derive(serde::Serialize)]
        struct Provider<'a> {
            proxies: &'a [Value],
        }
        Ok(serde_yaml_ng::to_string(&Provider {
            proxies: &self.proxies,
        })?)
    }

    /// 仅启用内部域名解析，不开放 DNS 入站；回环节点连解析器也不需要。
    pub fn test_config(
        &self,
        port: u16,
        secret: &str,
        interface: Option<&str>,
        dns: &crate::config::DnsConfig,
    ) -> CoreResult<String> {
        let mut resolver = serde_yaml_ng::Mapping::new();
        let enable = !self.only_loopback();
        resolver.insert("enable".into(), Value::Bool(enable));
        if enable {
            resolver.insert("enhanced-mode".into(), "redir-host".into());
            resolver.insert(
                "default-nameserver".into(),
                serde_yaml_ng::to_value(crate::generator::default_nameservers())?,
            );
            resolver.insert(
                "nameserver".into(),
                serde_yaml_ng::to_value(&dns.nameservers)?,
            );
            resolver.insert(
                "proxy-server-nameserver".into(),
                serde_yaml_ng::to_value(&dns.proxy_server_nameservers)?,
            );
        }
        let mut config = serde_yaml_ng::Mapping::new();
        for (key, value) in [
            (
                "external-controller",
                Value::String(format!("127.0.0.1:{port}")),
            ),
            ("secret", Value::String(secret.to_owned())),
            ("log-level", Value::String("silent".into())),
            ("allow-lan", Value::Bool(false)),
            ("mixed-port", Value::from(0)),
            (
                "tun",
                serde_yaml_ng::to_value(std::collections::BTreeMap::from([("enable", false)]))?,
            ),
            ("dns", Value::Mapping(resolver)),
            ("proxies", Value::Sequence(self.proxies.clone())),
        ] {
            config.insert(key.into(), value);
        }
        if let Some(name) = interface.filter(|s| !s.is_empty()) {
            config.insert("interface-name".into(), Value::String(name.to_owned()));
        }
        Ok(serde_yaml_ng::to_string(&config)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subscription::prepare;

    #[test]
    fn shared_names_filter_only_leading_notices_and_keep_all_real_nodes() {
        let mut yaml = String::from("mixed-port: 1234\nexternal-ui: bad\nproxies:\n");
        for name in [
            "剩余流量：5G",
            "Traffic: 3GB",
            "📍 / A",
            "📍 / A",
            "DIRECT",
            "到期时间：明天",
            "A 官网",
            "TrafficLight",
            "官网 example",
        ] {
            yaml.push_str(&format!(
                "  - {{name: '{name}', type: ss, server: 127.0.0.1}}\n"
            ));
        }
        let catalog = Catalog::from_profile(&prepare(&yaml).unwrap()).unwrap();
        assert_eq!(catalog.notices.len(), 4);
        assert!(catalog.only_loopback());
        assert_eq!(prepare(&yaml).unwrap().summary().proxy_count, 5);
        let names = catalog
            .nodes
            .iter()
            .map(|p| p.0.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["📍 / A", "📍 / A-01", "DIRECT-01", "A 官网", "TrafficLight"]
        );
        let config: Value = serde_yaml_ng::from_str(
            &catalog
                .test_config(2345, "secret", Some("en0"), &Default::default())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(config["mixed-port"].as_u64(), Some(0));
        assert_eq!(
            config["external-controller"].as_str(),
            Some("127.0.0.1:2345")
        );
        assert_eq!(config["interface-name"].as_str(), Some("en0"));
        assert_eq!(config["tun"]["enable"].as_bool(), Some(false));
        assert_eq!(config["dns"]["enable"].as_bool(), Some(false));
        assert!(config.get("external-ui").is_none());
        let provider: Value = serde_yaml_ng::from_str(&catalog.provider().unwrap()).unwrap();
        assert_eq!(config["proxies"], provider["proxies"]);
    }

    #[test]
    fn test_dns_matches_runtime_without_listening() {
        let yaml = "proxies: [{name: A, type: http, server: proxy.invalid, port: 80}]";
        let catalog = Catalog::from_profile(&prepare(yaml).unwrap()).unwrap();
        let mut config = crate::AppConfig::default();
        config.routing.dns.nameservers = vec!["127.0.0.2".into()];
        config.routing.dns.proxy_server_nameservers = vec!["127.0.0.3".into()];
        let test: Value = serde_yaml_ng::from_str(
            &catalog
                .test_config(2345, "secret", None, &config.routing.dns)
                .unwrap(),
        )
        .unwrap();
        let normal: Value = serde_yaml_ng::from_str(
            &crate::generator::generate(&config, &Default::default())
                .unwrap()
                .yaml,
        )
        .unwrap();
        for key in [
            "default-nameserver",
            "nameserver",
            "proxy-server-nameserver",
        ] {
            assert_eq!(test["dns"][key], normal["dns"][key]);
        }
        assert_eq!(test["dns"]["enable"], true);
        assert_eq!(test["dns"]["enhanced-mode"], "redir-host");
        assert!(test["dns"].get("listen").is_none());
    }

    #[test]
    fn an_all_notice_subscription_and_large_profiles_are_usable() {
        let yaml = format!(
            "proxies:\n{}",
            "  - {name: Expire, type: vmess}\n".repeat(501)
        );
        let catalog = Catalog::from_profile(&prepare(&yaml).unwrap()).unwrap();
        assert!(catalog.notices.is_empty());
        assert_eq!(catalog.nodes.len(), 501);
        assert_eq!(catalog.nodes[500], ("Expire-500".into(), "vmess".into()));
    }
}
