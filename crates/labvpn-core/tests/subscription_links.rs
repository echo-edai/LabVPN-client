use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use labvpn_core::subscription::{parse_clash, prepare, summarize, SubscriptionFormat};
use serde_yaml_ng::Value;

const LINKS: &str = include_str!("fixtures/share-links.txt");

#[test]
fn converts_six_protocols_and_round_trips_provider_names() {
    let sub = prepare(LINKS).unwrap();
    let summary = sub.summary();
    assert_eq!(summary.format, SubscriptionFormat::PlainLinks);
    assert_eq!(summary.proxy_count, 6);
    assert_eq!(
        summary.proxy_names,
        ["节点", "SSR 01", "WS 01", "节点-01", "Trojan", "节点-02"]
    );
    assert!(summary.warnings.is_empty());
    assert_eq!(parse_clash(&sub.yaml).unwrap(), sub.profile);
    assert_eq!(summarize(&sub.yaml).unwrap(), summary);
    let yaml: Value = serde_yaml_ng::from_str(&sub.yaml).unwrap();
    let nodes = yaml["proxies"].as_sequence().unwrap();
    for (node, expected) in nodes
        .iter()
        .zip(["ss", "ssr", "vmess", "vless", "trojan", "hysteria2"])
    {
        assert_eq!(node["type"], expected);
        assert!(node["port"].is_number());
    }
    assert_eq!(nodes[0]["password"], "sample+pass");
    assert_eq!(nodes[0]["plugin-opts"]["host"], "img.example.org");
    assert_eq!(nodes[1]["protocol"], "auth_aes128_md5");
    assert_eq!(nodes[1]["obfs-param"], "img.example.org");
    assert_eq!(nodes[1]["protocol-param"], "10:demo");
    assert_eq!(nodes[2]["alterId"], 0);
    assert_eq!(nodes[2]["ws-opts"]["path"], "/demo");
    assert_eq!(nodes[2]["ws-opts"]["headers"]["Host"], "cdn.example.org");
    assert_eq!(nodes[2]["servername"], "tls.example.org");
    assert_eq!(nodes[2]["tls"], true);
    assert_eq!(nodes[3]["server"], "2001:db8::1");
    assert_eq!(nodes[3]["grpc-opts"]["grpc-service-name"], "lab/service");
    assert_eq!(nodes[3]["reality-opts"]["short-id"], "1234");
    assert_eq!(nodes[4]["password"], "abc@def:+");
    assert_eq!(nodes[4]["ws-opts"]["path"], "/tunnel?a=1");
    assert_eq!(nodes[4]["alpn"][1], "http/1.1");
    assert_eq!(nodes[5]["ports"], "443,8443-8445");
    assert_eq!(nodes[5]["obfs-password"], "sample key");
    assert!(nodes[5].get("skip-cert-verify").is_none());
}

#[test]
fn decodes_wrapped_and_legacy_subscriptions() {
    let legacy = prepare(include_str!("fixtures/base64-sub.txt")).unwrap();
    assert_eq!(legacy.profile.proxy_names, ["🇭🇰 HK 01", "🇯🇵 JP 01"]);
    assert!(legacy.yaml.contains("hk1.example.com"));
    for engine in [STANDARD, URL_SAFE_NO_PAD] {
        let mut encoded = engine.encode(LINKS);
        encoded.insert_str(60, "\r\n  ");
        let encoded = format!("\u{feff}{encoded}\n");
        let result = prepare(&encoded).unwrap();
        assert_eq!(result.format, SubscriptionFormat::Base64Links);
        assert_eq!(result.profile, prepare(LINKS).unwrap().profile);
        assert_eq!(result.summary(), summarize(&result.yaml).unwrap());
    }
}

#[test]
fn skips_bad_lines_without_reporting_secrets() {
    let bad = "ss://bad\nvmess://x\nssr://!!!\ntrojan://private@host:99999\nvless://secret@host:80?type=unknown\nhy2://x@y:0\nunknown://z";
    let error = prepare(bad).err().unwrap().to_string();
    assert!(!error.contains("private") && !error.contains("secret"));
    let mixed = format!("# comment\n{bad}\n hy2://private@host.test#Lab%20VPN\n");
    let sub = prepare(&mixed).unwrap();
    let summary = sub.summary();
    assert_eq!(summary.proxy_names, ["Lab VPN"]);
    assert!(summary.warnings[0].contains('7'));
    assert!(!serde_json::to_string(&summary).unwrap().contains("private"));
    assert_eq!(summary, summarize(&sub.yaml).unwrap());
    assert!(prepare("ss://%xx@host:443").is_err());
}

#[test]
fn avoids_builtin_outbounds_and_preserves_transport_options() {
    let text = "vless://11111111-2222-4333-8444-555555555555@host.test:443?security=tls&type=tcp&flow=xtls-rprx-vision&fp=chrome#DIRECT\n\
                hy2://user%3Apass@[2001:db8::4]/?sni=host.test&insecure=1#DIRECT\n\
                trojan://test@host.test:443?type=grpc&serviceName=edge%2Fgrpc#GLOBAL";
    let sub = prepare(text).unwrap();
    assert_eq!(
        sub.profile.proxy_names,
        ["DIRECT-01", "DIRECT-02", "GLOBAL-01"]
    );
    let yaml: Value = serde_yaml_ng::from_str(&sub.yaml).unwrap();
    let nodes = &yaml["proxies"];
    assert_eq!(nodes[0]["flow"], "xtls-rprx-vision");
    assert_eq!(nodes[0]["client-fingerprint"], "chrome");
    assert_eq!(nodes[1]["port"], 443);
    assert_eq!(nodes[1]["password"], "user:pass");
    assert_eq!(nodes[1]["skip-cert-verify"], true);
    assert_eq!(nodes[2]["grpc-opts"]["grpc-service-name"], "edge/grpc");
}

#[test]
fn keeps_all_candidates_and_handles_colliding_suffixes() {
    let mut input = String::from("trojan://test@host:443#East-01\n");
    input.push_str(&"ss://aes-256-gcm:abc%3Ad@127.0.0.1:12345#East\n".repeat(205));
    let sub = prepare(&input).unwrap();
    assert_eq!(sub.profile.proxy_names[2], "East-02");
    assert_eq!(sub.profile.proxy_names[205], "East-205");
    assert_eq!(sub.summary().proxy_names.len(), 200);
    assert_eq!(sub.summary().proxy_count, 206);
    assert_eq!(sub.profile, parse_clash(&sub.yaml).unwrap());
}
