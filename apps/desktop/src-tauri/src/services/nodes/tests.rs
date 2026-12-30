use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

async fn listen() -> TcpListener {
    TcpListener::bind(("127.0.0.1", 0)).await.unwrap()
}

#[tokio::test]
async fn provider_delays_keep_name_and_event_order_independent() {
    let listener = listen().await;
    let api = MihomoApi::new(listener.local_addr().unwrap().port(), "key".into());
    let observed = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = observed.clone();
    let server = tokio::spawn(async move {
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let observed = observed.clone();
            tasks.push(tokio::spawn(async move {
                let mut lines = BufReader::new(&mut socket).lines();
                let request = lines.next_line().await.unwrap().unwrap();
                let mut auth = false;
                while let Some(line) = lines.next_line().await.unwrap() {
                    if line.is_empty() { break; }
                    auth |= line.eq_ignore_ascii_case("authorization: Bearer key");
                }
                assert!(auth);
                assert!(request.contains("/healthcheck?url=http%3A%2F%2F127.0.0.1%2Ftest%3Fx%3D1%26y%3D2&timeout=5000 "));
                let response = if request.contains("/providers/proxies/sub/%F0%9F%8C%8D%20%2F%20A/") {
                    timeout(Duration::from_secs(3), observed.notified()).await.unwrap();
                    "200 OK"
                } else {
                    assert!(request.contains("/providers/proxies/sub/B/"));
                    "504 Gateway Timeout"
                };
                let payload = r#"{"delay":42}"#;
                let reply = format!("HTTP/1.1 {response}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",payload.len());
                socket.write_all(reply.as_bytes()).await.unwrap();
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
    });
    let mut events = Vec::new();
    measure(
        &api,
        "http://127.0.0.1/test?x=1&y=2",
        true,
        vec![(0, "🌍 / A".into()), (1, "B".into())],
        |index, done, total, value| {
            events.push((index, done, total, value));
            if index == 1 {
                signal.notify_one();
            }
        },
    )
    .await;
    server.await.unwrap();
    assert_eq!(
        events,
        [(1, 1, 2, Err(NodeStatus::Timeout)), (0, 2, 2, Ok(42))]
    );
}

#[tokio::test]
async fn cancellation_drains_inflight_requests_and_preserves_finished_results() {
    let listener = listen().await;
    let api = MihomoApi::new(listener.local_addr().unwrap().port(), "key".into());
    let tests = Tests::default();
    let mut cancel = tests.generation.subscribe();
    let mut events = vec![];
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut ready = Some(tx);
    let run = async {
        let _guard = tests.running.lock().await;
        tokio::select! {
            biased;
            _ = cancel.changed() => {},
            _ = measure(&api,"http://127.0.0.1/",false,(0..400).map(|i|(i,i.to_string())).collect(),|_,done,total,value|{
                events.push((done,total,value));
                if let Some(tx) = ready.take() { let _ = tx.send(()); }
            }) => panic!("cancellation lost"),
        }
    };
    let control = async {
        let (mut first, _) = listener.accept().await.unwrap();
        let mut lines = BufReader::new(&mut first).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.is_empty() {
                break;
            }
        }
        first
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"delay\":32}",
            )
            .await
            .unwrap();
        rx.await.unwrap();
        assert!(tests.running.try_lock().is_err());
        tests.cancel_test().await.unwrap();
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(run, control);
    })
    .await
    .unwrap();
    assert_eq!(events, [(1, 400, Ok(32))]);
    assert!(tests.running.try_lock().is_ok());
}

#[tokio::test]
#[ignore = "通过 LABVPN_MIHOMO_BIN 单独指定随包核心，全部流量仅走回环"]
async fn real_temporary_core_releases_port_and_config() {
    let binary = std::path::PathBuf::from(std::env::var_os("LABVPN_MIHOMO_BIN").unwrap());
    let dir = std::env::temp_dir().join(format!("labvpn nodes {}", uuid::Uuid::new_v4()));
    let proxy = listen().await;
    let target = listen().await;
    let url = format!("http://{}/generate_204", target.local_addr().unwrap());
    let yaml = format!(
        "proxies:\n - {{name: '🌍 / A', type: http, server: 127.0.0.1, port: {}}}",
        proxy.local_addr().unwrap().port()
    );
    let catalog = Catalog::from_profile(&prepare(&yaml).unwrap()).unwrap();
    let mut core =
        temporary::Temporary::start(dir.clone(), &binary, &catalog, None, &Default::default())
            .await
            .unwrap();
    let ready = core.ready().await;
    let config_deleted = !dir.join("config.yaml").exists();
    let fake = fake_proxy(proxy);
    let result = core.api.node_delay("🌍 / A", &url, false).await;
    core.stop().await.unwrap();
    ready.unwrap();
    assert!(config_deleted && !dir.exists());
    assert!(result.is_ok(), "{result:?}");
    timeout(Duration::from_secs(2), fake)
        .await
        .unwrap()
        .unwrap();
    // 同一工作目录连续启停，交替覆盖就绪后退出和启动中取消。
    for index in 1..10 {
        let mut core =
            temporary::Temporary::start(dir.clone(), &binary, &catalog, None, &Default::default())
                .await
                .unwrap();
        if index % 2 == 0 {
            core.ready().await.unwrap();
        }
        core.stop().await.unwrap();
        assert!(!dir.exists());
    }
}

fn fake_proxy(proxy: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let (mut socket, _) = proxy.accept().await.unwrap();
        let mut lines = BufReader::new(&mut socket).lines();
        let first = lines.next_line().await.unwrap().unwrap();
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.is_empty() {
                break;
            }
        }
        if first.starts_with("CONNECT ") {
            socket
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    })
}

#[tokio::test]
#[ignore = "通过 LABVPN_MIHOMO_BIN 验证本地 provider、热切换和残留进程核验"]
async fn real_provider_selection_and_stale_recovery() {
    use super::super::{child, engine, ports};
    use std::process::Stdio;

    let binary = std::path::PathBuf::from(std::env::var_os("LABVPN_MIHOMO_BIN").unwrap());
    let dir = std::env::temp_dir().join(format!("labvpn provider {}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let proxy = listen().await;
    let target = listen().await;
    let url = format!("http://{}/generate_204", target.local_addr().unwrap());
    let yaml = format!(
        "proxies:\n - {{name: '🌍 / A', type: http, server: 127.0.0.1, port: {}}}",
        proxy.local_addr().unwrap().port()
    );
    let mut yaml = yaml;
    for name in [
        "剩余流量 10G",
        "套餐到期",
        "到期时间",
        "过期时间",
        "距离下次重置",
        "官网",
        "  Traffic: 1",
        "TrafficLight",
        "EXPirE",
        "Expires2",
        "ExpiresNow",
        "A 官网",
    ] {
        yaml.push_str(&format!(
            "\n - {{name: '{name}', type: http, server: 127.0.0.1, port: {}}}",
            proxy.local_addr().unwrap().port()
        ));
    }
    let expected = Catalog::from_profile(&prepare(&yaml).unwrap())
        .unwrap()
        .nodes
        .into_iter()
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    let filter = labvpn_core::subscription::notice_filter();
    let file = dir.join("config.yaml");
    let port = ports::free_port(&[]).unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    let config = format!(
        "external-controller: 127.0.0.1:{port}
secret: '{token}'
log-level: silent
mixed-port: 0
proxy-providers:
  sub:
    type: file
    path: ./sub.yaml
    exclude-filter: '{filter}'
    health-check: {{enable: false}}
proxy-groups:
  - {{name: '{}', type: select, proxies: ['{}'], use: [sub]}}
  - {{name: '{}', type: select, use: [sub]}}
rules: ['MATCH,REJECT']
",
        names::GROUP_PROXY,
        names::GROUP_AUTO,
        names::GROUP_AUTO
    );
    std::fs::write(dir.join("sub.yaml"), yaml).unwrap();
    std::fs::write(&file, config).unwrap();
    let mut core = tokio::process::Command::new(&binary)
        .arg("-d")
        .arg(&dir)
        .arg("-f")
        .arg(&file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = core.id().unwrap();
    child::register(
        &core,
        &dir.join("mihomo.pid"),
        &binary,
        vec![child::Listener::local(port)],
    )
    .unwrap();
    let api = MihomoApi::new(port, token);
    timeout(Duration::from_secs(5), async {
        while api.version().await.is_err() {
            assert!(core.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    let group = api
        .proxy_groups()
        .await
        .unwrap()
        .into_iter()
        .find(|group| group.name == names::GROUP_AUTO)
        .unwrap();
    assert_eq!(group.all, expected);
    let fake = fake_proxy(proxy);
    let delay = api.node_delay("🌍 / A", &url, true).await;
    assert!(delay.is_ok(), "{delay:?}");
    timeout(Duration::from_secs(2), fake)
        .await
        .unwrap()
        .unwrap();
    for name in ["🌍 / A", names::GROUP_AUTO] {
        api.select_proxy(names::GROUP_PROXY, name).await.unwrap();
        assert_eq!(api.current(names::GROUP_PROXY).await.as_deref(), Some(name));
    }
    assert_eq!(
        api.current(names::GROUP_AUTO).await.as_deref(),
        Some("🌍 / A")
    );
    // 针对同一个测试进程，只有目录和映像同时相符才能停止。
    use crate::platform::sidecar::retire;
    assert!(!retire(pid, &binary, &dir.join("other"), false).unwrap());
    assert!(!retire(pid, &std::env::current_exe().unwrap(), &dir, false).unwrap());
    assert!(core.try_wait().unwrap().is_none());
    let waiter = tokio::spawn(async move { core.wait().await.unwrap() });
    let recovery = engine::cleanup_stale_core(&dir, Some(&binary)).await;
    if let Err(e) = recovery {
        waiter.abort();
        panic!("{e}");
    }
    timeout(Duration::from_secs(3), waiter)
        .await
        .unwrap()
        .unwrap();
    assert!(!file.exists() && !dir.join("mihomo.pid").exists());
    crate::platform::probe_local_listener(port).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn node_contract_preserves_order_nulls_and_camel_case() {
    let node = SubscriptionNode {
        name: "🌍 / A".into(),
        protocol: "socks5".into(),
        status: NodeStatus::Timeout,
        delay: None,
        tested_at: Some("2026-12-30T00:00:00.000Z".into()),
    };
    let event = NodeDelayEvent {
        subscription_id: Some("profile".into()),
        node: node.clone(),
        done: 1,
        total: 2,
    };
    assert_eq!(events::NODE_DELAY, "nodes://delay");
    assert_eq!(
        serde_json::to_value(event).unwrap(),
        serde_json::json!({
            "subscriptionId":"profile","node":{"name":"🌍 / A","protocol":"socks5","delay":null,
            "testedAt":"2026-12-30T00:00:00.000Z","status":"timeout"},"done":1,"total":2
        })
    );
    let mut list = SubscriptionNodes {
        subscription_id: Some("profile".into()),
        nodes: vec![node.clone()],
        notices: vec![],
        mode: NodeSelectionMode::Auto,
        current: None,
        testing: false,
        last_tested_at: node.tested_at.clone(),
    };
    list.nodes.push(SubscriptionNode {
        name: "B".into(),
        ..node
    });
    assert_eq!(
        selection(
            &list.nodes,
            Some(vec![
                "B".into(),
                "B".into(),
                "🌍 / A".into(),
                "missing".into()
            ])
        ),
        [(0, "🌍 / A".into()), (1, "B".into())]
    );
    let json = serde_json::to_value(list).unwrap();
    assert_eq!(json["mode"], "auto");
    assert!(json["current"].is_null());
    assert_eq!(json["lastTestedAt"], "2026-12-30T00:00:00.000Z");
}
