use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use labvpn_core::config::{default_probe_targets, AppConfig, ProbeTarget, RoutingPreset};
use labvpn_core::generator::{generate, RuntimeContext};
use labvpn_core::probe::{
    detect_with, socket::IfaceRef, InterfaceInfo, ProbeAttempt, ProbeInput, ProbeRunner,
};
use labvpn_core::rules::{import, names, providers};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;

const HOST: &str = "forward.school.test";
const TIMEOUT: Duration = Duration::from_secs(10);

struct TunnelOnlyProbe;

impl ProbeRunner for TunnelOnlyProbe {
    fn probe(&self, _: &ProbeTarget, iface: Option<IfaceRef<'_>>) -> ProbeAttempt {
        let reaches_campus = iface.is_some_and(|iface| iface.name == "utun8");
        ProbeAttempt {
            ok: reaches_campus,
            bound: iface.is_some(),
            elapsed_ms: 10,
            detail: "模拟校内网关探测".into(),
        }
    }
}

struct WorkDir(PathBuf);

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn listen() -> TcpListener {
    TcpListener::bind(("127.0.0.1", 0)).await.unwrap()
}

async fn campus_proxy(listener: TcpListener, target: SocketAddr) {
    for _ in 0..2 {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut greeting = [0; 3];
        client.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 1, 0]);
        client.write_all(&[5, 0]).await.unwrap();

        let mut connect = [0; 5];
        client.read_exact(&mut connect).await.unwrap();
        assert_eq!(connect, [5, 1, 0, 3, HOST.len() as u8]);
        let mut host = vec![0; HOST.len()];
        client.read_exact(&mut host).await.unwrap();
        assert_eq!(host, HOST.as_bytes());
        assert_eq!(client.read_u16().await.unwrap(), target.port());

        // 测试代理只连接它自己的回环服务，不解析外部域名。
        let mut server = TcpStream::connect(target).await.unwrap();
        client
            .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
            .await
            .unwrap();
        tokio::io::copy_bidirectional(&mut client, &mut server)
            .await
            .unwrap();
    }
}

async fn connect_over_mixed(mixed: SocketAddr, destination: u16, http: bool) -> TcpStream {
    let mut stream = TcpStream::connect(mixed).await.unwrap();
    if http {
        let request =
            format!("CONNECT {HOST}:{destination} HTTP/1.1\r\nHost: {HOST}:{destination}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        while !response.ends_with(b"\r\n\r\n") {
            assert!(response.len() < 1024);
            response.push(stream.read_u8().await.unwrap());
        }
        assert!(response.starts_with(b"HTTP/1.1 200 "));
    } else {
        stream.write_all(&[5, 1, 0]).await.unwrap();
        assert_eq!(stream.read_u16().await.unwrap(), 0x0500);
        let mut request = vec![5, 1, 0, 3, HOST.len() as u8];
        request.extend_from_slice(HOST.as_bytes());
        request.extend_from_slice(&destination.to_be_bytes());
        stream.write_all(&request).await.unwrap();
        let mut reply = [0; 4];
        stream.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[..3], [5, 0, 0]);
        let addr_len = match reply[3] {
            1 => 4,
            3 => stream.read_u8().await.unwrap() as usize,
            4 => 16,
            other => panic!("unexpected SOCKS5 address type: {other}"),
        };
        stream.read_exact(&mut vec![0; addr_len + 2]).await.unwrap();
    }
    stream.write_all(b"ping").await.unwrap();
    let mut payload = [0; 4];
    stream.read_exact(&mut payload).await.unwrap();
    assert_eq!(&payload, b"pong");
    stream
}

#[tokio::test]
#[ignore = "requires the bundled mihomo sidecar (LABVPN_MIHOMO_BIN)"]
async fn clash_school_rules_forward_http_and_socks_through_one_mixed_port() {
    let binary = std::env::var_os("LABVPN_MIHOMO_BIN").expect("set LABVPN_MIHOMO_BIN");
    let path =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("campus-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(path.join("rules")).unwrap();
    let work = WorkDir(path);
    for (file, content) in providers::builtin_rule_files() {
        std::fs::write(work.0.join("rules").join(file), content).unwrap();
    }

    let mixed = listen().await;
    let controller = listen().await;
    let school = listen().await;
    let target = listen().await;
    let mixed_addr = mixed.local_addr().unwrap();
    let target_addr = target.local_addr().unwrap();
    let mut config = AppConfig::default();
    config.subscription.enabled = false;
    config.engine.mixed_port = mixed_addr.port();
    config.engine.controller_port = controller.local_addr().unwrap().port();
    config.engine.tun.enabled = false;
    config.engine.system_proxy = false;
    config.campus_vpn.managed = false;
    config.campus_vpn.socks_port = school.local_addr().unwrap().port();
    config.routing.preset = RoutingPreset::Minimal;
    config.routing.geo_rules = false;
    let source = format!(
        "mixed-port: {}\nproxies:\n  - {{name: school, type: socks5, server: 127.0.0.1, port: {}}}\nrules:\n  - DOMAIN,{HOST},school\n  - MATCH,REJECT\n",
        config.engine.mixed_port, config.campus_vpn.socks_port,
    );
    config.routing.imported_rules = import::preview(
        "clash.yaml",
        &source,
        import::Outlet::Reject,
        &BTreeMap::new(),
    )
    .unwrap()
    .profile
    .map(Arc::new);
    assert!(config.can_connect());
    // 默认路由指向 TUN，只有隧道能探测到校园网关；不得让 school 因此直连。
    let campus = detect_with(
        &TunnelOnlyProbe,
        &[
            InterfaceInfo {
                name: "en0".into(),
                index: Some(1),
                ip: "192.0.2.2".parse().ok(),
                prefix: Some(24),
                is_virtual: false,
            },
            InterfaceInfo {
                name: "utun8".into(),
                index: Some(2),
                ip: "198.18.0.1".parse().ok(),
                prefix: Some(16),
                is_virtual: true,
            },
        ],
        &ProbeInput {
            interface: Some("utun8".into()),
            targets: default_probe_targets(),
            ..Default::default()
        },
    );
    assert!(!campus.on_campus);
    let context = RuntimeContext {
        on_campus: campus.on_campus,
        vpn_configured: true,
        vpn_running: true,
        controller_secret: uuid::Uuid::new_v4().to_string(),
        ..Default::default()
    };
    let file = work.0.join("config.yaml");
    std::fs::write(&file, generate(&config, &context).unwrap().yaml).unwrap();
    let mut command = Command::new(&binary);
    command
        .arg("-d")
        .arg(&work.0)
        .arg("-f")
        .arg(&file)
        .kill_on_drop(true);
    let checked = Command::new(&binary)
        .arg("-t")
        .arg("-d")
        .arg(&work.0)
        .arg("-f")
        .arg(&file)
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    assert!(
        checked.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr)
    );
    drop((mixed, controller));
    let mut child = command.spawn().unwrap();
    tokio::time::timeout(TIMEOUT, async {
        while TcpStream::connect(mixed_addr).await.is_err() {
            assert!(child.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("mixed port did not start");

    let proxy = tokio::spawn(campus_proxy(school, target_addr));
    let echo = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = target.accept().await.unwrap();
            let mut bytes = [0; 4];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"ping");
            stream.write_all(b"pong").await.unwrap();
            // 保持连接以供查询，客户端关闭后继续接受下一个。
            assert_eq!(stream.read(&mut bytes).await.unwrap(), 0);
        }
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!(
        "http://127.0.0.1:{}/connections",
        config.engine.controller_port
    );
    tokio::time::timeout(TIMEOUT, async {
        for http in [true, false] {
            let stream = connect_over_mixed(mixed_addr, target_addr.port(), http).await;
            let snapshot: serde_json::Value = client
                .get(&url)
                .bearer_auth(&context.controller_secret)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            let local_port = stream.local_addr().unwrap().port().to_string();
            let connection = snapshot["connections"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| {
                    item["metadata"]["host"].as_str() == Some(HOST)
                        && item["metadata"]["sourcePort"].as_str() == Some(local_port.as_str())
                })
                .expect("控制接口应捕获这条正在使用的连接");
            assert_eq!(
                connection["chains"],
                serde_json::json!([names::PROXY_FDU, names::GROUP_CAMPUS])
            );
            drop(stream);
        }
        proxy.await.unwrap();
        echo.await.unwrap();
    })
    .await
    .expect("loopback forwarding did not complete");
    child.kill().await.unwrap();
}
