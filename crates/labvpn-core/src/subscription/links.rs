//! 分享链接转为本地 mihomo provider。只写协议允许的字段。
mod shadowsocks;
mod transport;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;

use serde::Serialize;
use serde_json::{json, Value};

use super::{decode_base64, ClashProfile, LinkSource, PreparedSubscription, SubscriptionFormat};
use crate::error::{CoreError, CoreResult};
use crate::rules::names;

#[derive(Serialize)]
struct Provider {
    proxies: Vec<Value>,
    #[serde(rename = "x-labvpn-links")]
    source: LinkSource,
}

pub(super) fn convert(
    text: &str,
    format: SubscriptionFormat,
) -> CoreResult<PreparedSubscription<'static>> {
    let mut proxies = Vec::new();
    let mut profile = ClashProfile::default();
    // 防止选择名为 DIRECT 的节点时实际切到了内置直连出口。
    let mut used: HashSet<_> = names::all_groups().into_iter().collect();
    used.extend([names::DIRECT, names::REJECT, names::PROXY_FDU, "GLOBAL"].map(String::from));
    let mut suffixes = HashMap::new();
    let mut skipped = 0;
    for line in text
        .lines()
        .map(|s| s.trim().trim_start_matches('\u{feff}').trim())
    {
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let Some(mut node) = parse_link(line) else {
            skipped += 1;
            continue;
        };
        let base = node["name"].as_str().unwrap_or_default().trim().to_owned();
        let mut name = base.clone();
        // 已存在同名带序号节点时继续递增，保持界面与核心一致。
        while !used.insert(name.clone()) {
            let suffix = suffixes.entry(base.clone()).or_insert(0usize);
            *suffix += 1;
            name = format!("{base}-{suffix:02}");
        }
        node["name"] = json!(name);
        profile.proxy_names.push(name);
        proxies.push(node);
    }
    if proxies.is_empty() {
        return Err(CoreError::Subscription(
            "没有可用的分享链接，请检查协议和链接格式 / No valid share links found".into(),
        ));
    }
    let source = LinkSource { format, skipped };
    let yaml = serde_yaml_ng::to_string(&Provider { proxies, source })?;
    Ok(PreparedSubscription {
        yaml: yaml.into(),
        format,
        profile,
        skipped,
    })
}

fn parse_link(line: &str) -> Option<Value> {
    let (scheme, body) = line.split_once("://")?;
    let (body, fragment) = split(body, '#');
    let (address, query) = split(body, '?');
    let query = Params::parse(query)?;
    let mut node = match scheme.to_ascii_lowercase().as_str() {
        "ss" => shadowsocks::ss(address, &query)?,
        "ssr" => shadowsocks::ssr(address)?,
        "vmess" if !address.contains('@') => transport::vmess(address)?,
        "vmess" => transport::uri("vmess", address, &query)?,
        "vless" => transport::uri("vless", address, &query)?,
        "trojan" => transport::uri("trojan", address, &query)?,
        "hy2" | "hysteria2" => transport::hysteria(address, &query)?,
        _ => return None,
    };
    let label = percent_decode(fragment)?;
    let name = if label.trim().is_empty() {
        node["name"].as_str().unwrap_or_default()
    } else {
        label.trim()
    };
    let name = if name.trim().is_empty() {
        node["server"].as_str()?
    } else {
        name.trim()
    };
    if name.chars().any(char::is_control) {
        return None;
    }
    node["name"] = json!(name);
    Some(node)
}

fn split(text: &str, separator: char) -> (&str, &str) {
    text.split_once(separator).unwrap_or((text, ""))
}

/// 协议密码和 Base64 中的加号是字面量。
pub fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn decode(text: &str) -> Option<String> {
    decode_base64(text)
        .ok()
        .filter(|s| !s.contains(char::REPLACEMENT_CHARACTER))
}

#[derive(Default)]
struct Params(BTreeMap<String, String>);

impl Params {
    fn parse(raw: &str) -> Option<Self> {
        let mut values = BTreeMap::new();
        for item in raw.split('&').filter(|s| !s.is_empty()) {
            let (key, value) = split(item, '=');
            values.insert(
                percent_decode(key)?.to_ascii_lowercase(),
                percent_decode(value)?,
            );
        }
        Some(Self(values))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    fn flag(&self, key: &str) -> bool {
        self.get(key)
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    }
}

fn endpoint(address: &str) -> Option<(&str, &str)> {
    address.trim_end_matches('/').rsplit_once(':')
}

fn node(kind: &str, host: &str, port: &str) -> Option<Value> {
    let host = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    let port = port.parse::<u16>().ok()?;
    if port == 0 || host.is_empty() || host.len() > 253 {
        return None;
    }
    if host.parse::<IpAddr>().is_err()
        && !host.trim_end_matches('.').split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        })
    {
        return None;
    }
    Some(json!({"type": kind, "server":host, "port":port, "udp":true}))
}
