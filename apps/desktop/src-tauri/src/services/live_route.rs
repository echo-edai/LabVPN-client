//! 实时分流诊断：以核心对真实连接的处理为准，核对离线推算。

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use labvpn_core::conn_log::{self, LiveRoute};
use reqwest::Url;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use super::mihomo_api::{ConnectionInfo, MihomoApi};
use crate::dto::LiveHit;
use crate::error::CmdResult;

/// 解析用户输入的网址、`主机:端口`、域名或 IP；没写端口时按 HTTPS。
pub fn parse_target(input: &str) -> Option<(String, u16)> {
    let input = input.trim();
    if let Ok(ip) = input.parse::<IpAddr>() {
        return Some((ip.to_string(), 443));
    }
    let (scheme, rest) = input
        .split_once("://")
        .filter(|(scheme, _)| scheme.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .unwrap_or(("https", input));
    let scheme = match scheme.eq_ignore_ascii_case("http") {
        true => "http",
        false => "https",
    };
    let url = Url::parse(&format!("{scheme}://{rest}")).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']);
    Some((
        host.trim_end_matches('.').to_string(),
        url.port_or_known_default()?,
    ))
}

/// 经核心向目标发起一条测试连接，读出它走了哪条规则；到时限仍不知道时返回 `None`。
pub async fn probe(
    api: &MihomoApi,
    mixed_port: u16,
    host: &str,
    port: u16,
    limit: Duration,
) -> CmdResult<Option<LiveRoute>> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, mixed_port)).await?;
    let source = stream.local_addr()?.to_string();
    let authority = match host.parse::<Ipv6Addr>() {
        Ok(ip) => format!("[{ip}]:{port}"),
        Err(_) => format!("{host}:{port}"),
    };
    let request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n");

    let search = async {
        let logged = api.first_log(|line| conn_log::route_of(line, &source));
        let listed = async {
            // 核心不确认日志订阅，先留一点时间让它生效。
            tokio::time::sleep(Duration::from_millis(50)).await;
            stream.write_all(request.as_bytes()).await?;
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                if let Some(route) = open_route(api, &source).await? {
                    return CmdResult::Ok(route);
                }
            }
        };
        tokio::select! {
            // 日志只写链路的首尾，连上的目标再到连接列表里取完整的。
            Some(route) = logged => match route.error {
                Some(_) => Ok(route),
                None => Ok(open_route(api, &source).await?.unwrap_or(route)),
            },
            route = listed => route,
        }
    };
    match tokio::time::timeout(limit, search).await {
        Ok(route) => route.map(Some),
        Err(_) => Ok(None),
    }
}

async fn open_route(api: &MihomoApi, source: &str) -> CmdResult<Option<LiveRoute>> {
    let connections = api.connections().await?;
    Ok(connections
        .into_iter()
        .find(|connection| connection.source == source)
        .map(|connection| LiveRoute {
            rule: conn_log::rule_text(&connection.rule, &connection.rule_payload),
            chain: outermost_first(connection.chains),
            error: None,
        }))
}

/// 核心从实际出口往外层代理组排列，界面按流量经过的顺序显示。
fn outermost_first(mut chains: Vec<String>) -> Vec<String> {
    chains.reverse();
    chains
}

/// 把活动连接按目标和走向合并，最近有新连接的在前。
pub fn hits(connections: Vec<ConnectionInfo>) -> Vec<LiveHit> {
    let mut rows = BTreeMap::new();
    for connection in connections {
        let target = match connection.host.is_empty() {
            true => connection.destination_ip,
            false => connection.host,
        };
        if target.is_empty() || connection.chains.is_empty() {
            continue;
        }
        let rule = conn_log::rule_text(&connection.rule, &connection.rule_payload);
        let route = (target, rule, outermost_first(connection.chains));
        let (latest, count, upload, download) = rows.entry(route).or_insert((0, 0, 0, 0));
        *latest = connection.started.max(*latest);
        *count += 1;
        *upload += connection.upload;
        *download += connection.download;
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|(_, (latest, ..))| Reverse(*latest));
    rows.into_iter()
        .map(
            |((target, rule, chain), (_, connections, upload, download))| LiveHit {
                target,
                rule,
                chain,
                connections,
                upload,
                download,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::watch;

    #[test]
    fn targets_keep_host_and_port() {
        for (input, host, port) in [
            ("https://www.fudan.edu.cn/a?b=c", "www.fudan.edu.cn", 443),
            ("http://a.example.com", "a.example.com", 80),
            ("https://a.example.com:8443/", "a.example.com", 8443),
            ("a.example.com/path", "a.example.com", 443),
            (" A.Example.com. ", "a.example.com", 443),
            ("ssh://user@a.example.com:2222", "a.example.com", 2222),
            ("printer", "printer", 443),
            ("10.1.2.3", "10.1.2.3", 443),
            ("10.1.2.3:22", "10.1.2.3", 22),
            ("2001:db8::1", "2001:db8::1", 443),
            ("http://[2001:db8::1]:8080/x", "2001:db8::1", 8080),
            ("例子.中国", "xn--fsqu00a.xn--fiqs8s", 443),
            (
                "a.example.com/go?to=http://b.example.com",
                "a.example.com",
                443,
            ),
        ] {
            assert_eq!(
                parse_target(input),
                Some((host.to_string(), port)),
                "{input}"
            );
        }
    }

    /// 主机会写进发给核心的请求，不能夹带空白或其他内容。
    #[test]
    fn rejects_input_without_a_host() {
        for input in [
            "",
            "  ",
            "https://",
            "a b.example.com",
            "a.example.com:99999",
            "a.example.com\r\nHost: b",
        ] {
            assert_eq!(parse_target(input), None, "{input:?}");
        }
        let (host, _) = parse_target("a.example.com/\r\nX: y").unwrap();
        assert_eq!(host, "a.example.com");
    }

    /// 假核心：混合端口记录 `CONNECT`，控制端口随后给出连接列表与日志。
    struct Core {
        api: MihomoApi,
        mixed_port: u16,
        requests: Arc<Mutex<Vec<String>>>,
    }

    async fn head(stream: &mut TcpStream) -> String {
        let mut lines = BufReader::new(stream).lines();
        let mut head = String::new();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.is_empty() {
                break;
            }
            head.push_str(&line);
            head.push('\n');
        }
        head
    }

    async fn core(connections: fn(u16) -> String, log: fn(u16) -> Option<String>) -> Core {
        let mixed = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let control = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let mixed_port = mixed.local_addr().unwrap().port();
        let api = MihomoApi::new(control.local_addr().unwrap().port(), "test-secret".into());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (connected, source) = watch::channel(0u16);
        let seen = Arc::clone(&requests);
        tokio::spawn(async move {
            let mut open = Vec::new();
            loop {
                let (mut stream, peer) = mixed.accept().await.unwrap();
                let head = head(&mut stream).await;
                // 其他测试可能只连接端口探测，不发送请求。
                if !head.starts_with("CONNECT ") {
                    continue;
                }
                seen.lock().unwrap().push(head);
                stream
                    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .await
                    .unwrap();
                connected.send_replace(peer.port());
                open.push(stream);
            }
        });
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = control.accept().await.unwrap();
                let mut source = source.clone();
                tokio::spawn(async move {
                    let head = head(&mut stream).await;
                    if head.is_empty() {
                        return;
                    }
                    assert!(
                        head.to_lowercase()
                            .contains("authorization: bearer test-secret"),
                        "{head}"
                    );
                    if head.starts_with("GET /connections ") {
                        let body = connections(*source.borrow());
                        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                        let _ = stream.write_all(reply.as_bytes()).await;
                    } else if head.starts_with("GET /logs?level=info ") {
                        let port = *source.wait_for(|port| *port != 0).await.unwrap();
                        // 与真实核心一样，有了第一条日志才返回响应头。
                        let Some(line) = log(port) else {
                            return std::future::pending().await;
                        };
                        let other = r#"{"type":"info","payload":"[TCP] 127.0.0.1:1 --> www.example.org:443 match Match using DIRECT"}"#;
                        let line = serde_json::json!({ "type": "info", "payload": line });
                        let reply = format!("HTTP/1.1 200 OK\r\n\r\n{other}\n{line}\n");
                        let _ = stream.write_all(reply.as_bytes()).await;
                        std::future::pending().await
                    } else {
                        panic!("意外的请求：{head}");
                    }
                });
            }
        });
        Core {
            api,
            mixed_port,
            requests,
        }
    }

    fn connection(source: String, chains: &[&str], rule: &str, payload: &str) -> serde_json::Value {
        let port = source.rsplit(':').next().unwrap().to_string();
        serde_json::json!({
            "metadata": { "sourceIP": "127.0.0.1", "sourcePort": port, "host": "www.example.org" },
            "chains": chains,
            "rule": rule,
            "rulePayload": payload,
        })
    }

    #[tokio::test]
    async fn reports_the_whole_chain_of_an_open_connection() {
        let core = core(
            |source| {
                let mut list = vec![connection(
                    "127.0.0.1:1".into(),
                    &["DIRECT"],
                    "DomainSuffix",
                    "example.org",
                )];
                if source != 0 {
                    list.push(connection(
                        format!("127.0.0.1:{source}"),
                        &["[HK] 01", "♻️ 自动选择", "🚀 代理", "🐟 漏网之鱼"],
                        "Match",
                        "",
                    ));
                }
                serde_json::json!({ "connections": list }).to_string()
            },
            |_| None,
        )
        .await;
        let route = probe(
            &core.api,
            core.mixed_port,
            "www.example.org",
            443,
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(
            route,
            Some(LiveRoute {
                rule: "MATCH".into(),
                chain: ["🐟 漏网之鱼", "🚀 代理", "♻️ 自动选择", "[HK] 01"]
                    .map(String::from)
                    .to_vec(),
                error: None,
            })
        );
        let requests = core.requests.lock().unwrap();
        assert_eq!(
            *requests,
            ["CONNECT www.example.org:443 HTTP/1.1\nHost: www.example.org:443\n"]
        );
    }

    /// 连不上的目标不在连接列表里，只有日志说明它命中了什么。
    #[tokio::test]
    async fn reports_the_rule_of_an_unreachable_target() {
        let core = core(
            |_| r#"{"connections":null}"#.into(),
            |source| Some(format!("[TCP] dial 🎓 校内 (match RuleSet/FDUIP) 127.0.0.1:{source}(labvpn) --> 10.1.2.3:443 error: i/o timeout")),
        )
        .await;
        let route = probe(
            &core.api,
            core.mixed_port,
            "10.1.2.3",
            443,
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(
            route,
            Some(LiveRoute {
                rule: "RULE-SET,FDUIP".into(),
                chain: vec!["🎓 校内".into()],
                error: Some("i/o timeout".into())
            })
        );
    }

    /// 对端可能立刻断开，来不及出现在连接列表里。
    #[tokio::test]
    async fn short_connections_are_still_reported() {
        let core = core(
            |_| r#"{"connections":[]}"#.into(),
            |source| Some(format!("[TCP] 127.0.0.1:{source} --> [2001:db8::1]:22 match Match using 🐟 漏网之鱼[DIRECT]")),
        )
        .await;
        let route = probe(
            &core.api,
            core.mixed_port,
            "2001:db8::1",
            22,
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(
            route,
            Some(LiveRoute {
                rule: "MATCH".into(),
                chain: vec!["🐟 漏网之鱼".into(), "DIRECT".into()],
                error: None
            })
        );
        assert!(core.requests.lock().unwrap()[0].starts_with("CONNECT [2001:db8::1]:22 HTTP/1.1\n"));
    }

    #[tokio::test]
    async fn silence_is_not_a_result() {
        let core = core(|_| r#"{"connections":[]}"#.into(), |_| None).await;
        let started = Instant::now();
        let route = probe(
            &core.api,
            core.mixed_port,
            "www.example.org",
            443,
            Duration::from_millis(400),
        )
        .await
        .unwrap();
        assert_eq!(route, None);
        assert!(started.elapsed() >= Duration::from_millis(400));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(core.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn hits_merge_connections_with_the_same_route() {
        let info = |host: &str, ip: &str, chains: &[&str], started: i64| ConnectionInfo {
            host: host.into(),
            destination_ip: ip.into(),
            chains: chains.iter().map(|name| name.to_string()).collect(),
            rule: "RuleSet".into(),
            rule_payload: "MetaCn".into(),
            upload: 10,
            download: 100,
            started,
            ..Default::default()
        };
        let rows = hits(vec![
            info("a.example.com", "192.0.2.1", &["DIRECT"], 1),
            info("", "192.0.2.9", &["HK 01", "🚀 代理"], 3),
            info("a.example.com", "192.0.2.2", &["DIRECT"], 5),
            info("a.example.com", "192.0.2.1", &["HK 01", "🚀 代理"], 2),
            info("", "", &["DIRECT"], 9),
            info("b.example.com", "", &[], 9),
        ]);
        let summary: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.target.as_str(),
                    row.chain.join(" → "),
                    row.connections,
                    row.upload,
                    row.download,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("a.example.com", "DIRECT".to_string(), 2, 20, 200),
                ("192.0.2.9", "🚀 代理 → HK 01".to_string(), 1, 10, 100),
                ("a.example.com", "🚀 代理 → HK 01".to_string(), 1, 10, 100),
            ]
        );
        assert!(rows.iter().all(|row| row.rule == "RULE-SET,MetaCn"));
    }
}
