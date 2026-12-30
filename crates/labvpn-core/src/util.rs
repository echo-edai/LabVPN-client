//! 通用工具：脱敏、哈希、IP/CIDR 解析、进程名归一化等。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use sha2::{Digest, Sha256};

/// 计算字符串的 SHA-256 十六进制摘要。
pub fn sha256_hex(input: impl AsRef<[u8]>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_ref());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 链接里能当凭据用的部分：用户信息、名称带密钥字样的参数，以及形似令牌的路径和参数。
///
/// 不少订阅把令牌放在路径里，例如 `https://x/link/AbC123xyz`。
pub fn url_secrets(url: &str) -> Vec<&str> {
    const KEYS: [&str; 6] = ["token", "key", "secret", "passwd", "password", "auth"];
    // 令牌较长，且通常混有数字；`client`、`subscribe` 这类路径不算。
    let looks_secret =
        |part: &str| part.len() >= 16 || (part.len() >= 8 && part.contains(char::is_numeric));
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (address, query) = url.split_once('?').unwrap_or((url, ""));
    let mut segments = address.split('/');
    let mut found = Vec::new();
    if let Some((user, _)) = segments.next().and_then(|host| host.rsplit_once('@')) {
        found.push(user);
    }
    found.extend(segments.filter(|part| looks_secret(part)));
    found.extend(query.split(['&', '#']).filter_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or(("", pair));
        let key = key.to_ascii_lowercase();
        let named = KEYS.iter().any(|name| key.contains(name));
        (!value.is_empty() && (named || looks_secret(value))).then_some(value)
    }));
    found
}

/// 对链接脱敏，用于界面、日志与诊断文件。
///
/// 例如 `https://x/sub?token=abc&name=a` -> `https://x/sub?token=***&name=a`
pub fn redact_url(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    for secret in url_secrets(input) {
        let start = secret.as_ptr() as usize - rest.as_ptr() as usize;
        out.push_str(&rest[..start]);
        out.push_str("***");
        rest = &rest[start + secret.len()..];
    }
    out.push_str(rest);
    out
}

/// 对任意密钥字符串脱敏，仅保留首尾各 2 个字符。
pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    match chars.len() {
        0 => String::new(),
        1..=4 => "***".to_string(),
        n => {
            let head: String = chars[..2].iter().collect();
            let tail: String = chars[n - 2..].iter().collect();
            format!("{head}***{tail}")
        }
    }
}

/// 人类可读字节数。
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[0])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

/// 解析 IP 字面量（v4/v6），失败返回 `None`。
pub fn parse_ip(input: &str) -> Option<IpAddr> {
    input.trim().parse::<IpAddr>().ok()
}

/// 简单 IPv4 CIDR 解析：返回 (网络地址, 前缀长度)。
///
/// 只接受合法前缀与规范网络地址（主机位为 0），避免生成 mihomo 无法识别的规则。
pub fn parse_cidr_v4(input: &str) -> Option<(Ipv4Addr, u8)> {
    let (addr, prefix) = input.trim().split_once('/')?;
    let addr: Ipv4Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0u32
    } else {
        u32::MAX << (32 - prefix)
    };
    let net = u32::from(addr) & mask;
    Some((Ipv4Addr::from(net), prefix))
}

/// 简单 IPv6 CIDR 解析：返回 (网络地址, 前缀长度)。
pub fn parse_cidr_v6(input: &str) -> Option<(Ipv6Addr, u8)> {
    let (addr, prefix) = input.trim().split_once('/')?;
    let addr: Ipv6Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 128 {
        return None;
    }
    let mask = if prefix == 0 {
        0u128
    } else {
        u128::MAX << (128 - prefix)
    };
    let net = u128::from(addr) & mask;
    Some((Ipv6Addr::from(net), prefix))
}

/// 判断字符串是否为合法 IP 或 CIDR（v4/v6 均可）。
pub fn is_ip_or_cidr(input: &str) -> bool {
    input.contains('/') && (parse_cidr_v4(input).is_some() || parse_cidr_v6(input).is_some())
        || parse_ip(input).is_some()
}

/// 判断 CIDR 是否属于私有/本地保留网段（v4 简易判断）。
pub fn is_private_v4(addr: Ipv4Addr) -> bool {
    addr.is_private() || addr.is_loopback() || addr.is_link_local() || addr.is_unspecified()
}

/// 校验域名（允许通配 `*.` 前缀）。
pub fn is_domain(input: &str) -> bool {
    let domain = input.trim().trim_start_matches("*.").trim_end_matches('.');
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return false;
    }
    domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// 各国家和地区通用的二级后缀，如 `edu.cn`、`co.uk`。
const SECOND_LEVEL_SUFFIXES: [&str; 8] = ["ac", "co", "com", "edu", "gov", "mil", "net", "org"];

/// `.cn` 按省级行政区开放的二级后缀，如 `sh.cn`。
const CN_REGION_SUFFIXES: [&str; 34] = [
    "ah", "bj", "cq", "fj", "gd", "gs", "gx", "gz", "ha", "hb", "he", "hi", "hk", "hl", "hn", "jl",
    "js", "jx", "ln", "mo", "nm", "nx", "qh", "sc", "sd", "sh", "sn", "sx", "tj", "tw", "xj", "xz",
    "yn", "zj",
];

/// 取可注册域名，如 `vpn2.tongji.edu.cn` 得到 `tongji.edu.cn`。
///
/// 公共后缀、单个标签和 IP 返回 `None`。只内置常见二级后缀，足够判断校园网关和登录站点，
/// 不为此引入完整的公共后缀表。
pub fn registrable_domain(host: &str) -> Option<String> {
    let host = normalize_domain(host);
    let host = host.trim_start_matches("*.").trim_start_matches('.');
    if !is_domain(host) || parse_ip(host).is_some() {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let suffix = match labels.as_slice() {
        [.., second, "cn"] if CN_REGION_SUFFIXES.contains(second) => 2,
        [.., second, top] if top.len() == 2 && SECOND_LEVEL_SUFFIXES.contains(second) => 2,
        _ => 1,
    };
    let start = labels.len().checked_sub(suffix + 1)?;
    Some(labels[start..].join("."))
}

/// 从可执行文件路径中提取进程名（去目录、去 `.exe`）。
pub fn process_name(binary: &str) -> String {
    let file = binary.rsplit(['/', '\\']).next().unwrap_or(binary).trim();
    let file = file.strip_suffix(".exe").unwrap_or(file);
    file.to_string()
}

/// 规范化域名（小写、去尾部点）。
pub fn normalize_domain(input: &str) -> String {
    input
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_string()
}

/// 生成「规则目标」显示名：把内部组名转成人类可读描述。
pub fn outbound_display(outbound: &str) -> String {
    match outbound {
        "DIRECT" => "直连".to_string(),
        "REJECT" => "拦截".to_string(),
        other => other.to_string(),
    }
}

/// 把参数数组拼成一条 Windows 命令行，按 C 运行库的解析规则加引号。
///
/// 仅用于只接受整条字符串的系统接口；普通子进程直接传参数数组。
pub fn windows_command_line<S: AsRef<str>>(args: &[S]) -> String {
    let quoted: Vec<String> = args.iter().map(|arg| quote_windows(arg.as_ref())).collect();
    quoted.join(" ")
}

fn quote_windows(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '"']) {
        return arg.to_string();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for ch in arg.chars() {
        // 引号前的反斜杠要加倍，引号自身再加一个
        if ch == '"' {
            quoted.push_str(&"\\".repeat(backslashes + 1));
        }
        backslashes = if ch == '\\' { backslashes + 1 } else { 0 };
        quoted.push(ch);
    }
    quoted.push_str(&"\\".repeat(backslashes));
    quoted.push('"');
    quoted
}

/// 截断长字符串用于日志。
pub fn truncate(input: &str, max: usize) -> String {
    let chars: Vec<char> = input.chars().collect();
    if chars.len() <= max {
        return input.to_string();
    }
    format!("{}…", chars[..max].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_command_line_keeps_arguments_apart() {
        for (arg, expected) in [
            ("serve", "serve"),
            (r"C:\LabVPN\mihomo.exe", r"C:\LabVPN\mihomo.exe"),
            (
                r"C:\Users\张 三\AppData\helper.token",
                r#""C:\Users\张 三\AppData\helper.token""#,
            ),
            // 结尾的反斜杠不能吃掉右引号
            (r"D:\Lab VPN\", r#""D:\Lab VPN\\""#),
            (r#"a"b"#, r#""a\"b""#),
            (r#"a\"b c"#, r#""a\\\"b c""#),
            ("", r#""""#),
        ] {
            assert_eq!(windows_command_line(&[arg]), expected, "{arg}");
        }
        assert_eq!(
            windows_command_line(&["serve", "--workdir", r"C:\Program Files\LabVPN"]),
            r#"serve --workdir "C:\Program Files\LabVPN""#
        );
    }

    #[test]
    fn redact_token_query() {
        let url = "https://api.example.com/sub?token=abc123&name=XFLTD";
        let out = redact_url(url);
        assert!(out.contains("token=***"));
        assert!(out.contains("name=XFLTD"));
        assert!(!out.contains("abc123"));
    }

    #[test]
    fn redacts_tokens_wherever_providers_put_them() {
        for (url, expected) in [
            (
                "https://a.test/link/AbC123xyz?sub=1",
                "https://a.test/link/***?sub=1",
            ),
            (
                "https://a.test/api/v1/client/subscribe?token=ab12&flag=clash",
                "https://a.test/api/v1/client/subscribe?token=***&flag=clash",
            ),
            (
                "https://u:p@a.test:8443/s/0123456789abcdef",
                "https://***@a.test:8443/s/***",
            ),
            (
                "https://conv.test/sub?target=clash&url=https%3A%2F%2Fa.test%2Flink",
                "https://conv.test/sub?target=clash&url=***",
            ),
            ("https://a.test/s?5f3c9a7b21", "https://a.test/s?***"),
            ("file:///tmp/sub.yaml", "file:///tmp/sub.yaml"),
            ("", ""),
        ] {
            assert_eq!(redact_url(url), expected);
        }
    }

    #[test]
    fn masks_short_and_long_secrets() {
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("abc"), "***");
        assert_eq!(mask_secret("abcdefgh"), "ab***gh");
    }

    #[test]
    fn parses_cidrs() {
        assert!(parse_cidr_v4("10.0.0.0/8").is_some());
        assert!(parse_cidr_v4("10.1.2.3/8").is_some());
        assert!(parse_cidr_v4("10.0.0.0/33").is_none());
        assert!(parse_cidr_v6("2001:da8:8001::/48").is_some());
        assert!(parse_ip("202.120.224.26").is_some());
        assert!(!is_ip_or_cidr("not-an-ip"));
    }

    #[test]
    fn validates_domains() {
        assert!(is_domain("fudan.edu.cn"));
        assert!(is_domain("*.fudan.edu.cn"));
        assert!(!is_domain("no-dot"));
        assert!(!is_domain("-bad.com"));
    }

    #[test]
    fn finds_the_registrable_domain() {
        for (host, expected) in [
            ("vpn2.tongji.edu.cn", Some("tongji.edu.cn")),
            ("tongji.edu.cn", Some("tongji.edu.cn")),
            ("IAM.Tongji.edu.cn.", Some("tongji.edu.cn")),
            ("fudan.sh.cn", Some("fudan.sh.cn")),
            ("a.b.example.com", Some("example.com")),
            ("lib.example.co.uk", Some("example.co.uk")),
            ("oa.example.cn", Some("example.cn")),
            ("edu.cn", None),
            ("co.uk", None),
            ("cn", None),
            ("localhost", None),
            ("", None),
            ("202.120.188.205", None),
            ("bad host.example.com", None),
        ] {
            assert_eq!(registrable_domain(host).as_deref(), expected, "{host:?}");
        }
    }

    #[test]
    fn extracts_process_names() {
        assert_eq!(process_name("/usr/local/bin/fdu-connect"), "fdu-connect");
        assert_eq!(process_name("C:\\LabVPN\\fdu-connect.exe"), "fdu-connect");
    }
}
