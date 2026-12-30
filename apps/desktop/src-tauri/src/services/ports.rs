//! 按核心的实际运行权限选择 TCP 端口。

use std::io;
use std::time::Duration;

use labvpn_core::config::EngineConfig;

use crate::dto::EngineStatus;
use crate::error::{CmdResult, CommandError};

/// 混合端口是客户端入口，只允许内部控制端口在冲突时换号。
/// `follow` 表示系统代理会跟随实际端口，这时可以临时避开系统还没放开的端口。
pub(super) async fn choose(
    mut mixed: u16,
    controller: u16,
    campus_socks: Option<u16>,
    campus_forward: Option<u16>,
    tongji_socks: Option<u16>,
    helper: bool,
    follow: bool,
) -> CmdResult<(u16, u16, Vec<String>)> {
    if campus_socks == Some(mixed) || tongji_socks == Some(mixed) {
        return Err(campus_port_conflict(mixed));
    }
    if campus_forward == Some(mixed) {
        return Err(forward_port_conflict(mixed));
    }
    let mut warnings = Vec::new();
    if let Err(err) = available(mixed, helper).await {
        if !(follow && lingering(mixed).await) {
            return Err(CommandError::new(
                "port",
                format!("混合代理端口 127.0.0.1:{mixed} 不可用，请释放或在设置中修改 / Mixed proxy port is unavailable; free it or change it in Settings: {err}"),
            ));
        }
        let mut avoid = vec![controller, super::helper::default_port()];
        avoid.extend(
            campus_socks
                .into_iter()
                .chain(campus_forward)
                .chain(tongji_socks),
        );
        let next = replacement(mixed, &avoid).await?;
        warnings.push(format!("系统还没放开混合端口 {mixed}，这次改用 {next} / Port {mixed} is still held by the system, using {next} this time"));
        mixed = next;
    }
    let controller = pick(
        controller,
        "控制端口 / Controller port",
        helper,
        &[
            mixed,
            campus_socks.unwrap_or(0),
            campus_forward.unwrap_or(0),
            tongji_socks.unwrap_or(0),
        ],
        &mut warnings,
    )
    .await?;
    Ok((mixed, controller, warnings))
}

pub(super) fn campus_port_conflict(port: u16) -> CommandError {
    CommandError::new(
        "port",
        format!("校内 SOCKS5 端口 {port} 不能与 LabVPN 核心端口共用 / Campus SOCKS5 must use a different port from the LabVPN core"),
    )
}

pub(super) fn forward_port_conflict(port: u16) -> CommandError {
    CommandError::new(
        "vpnForward",
        format!(
            "转发监听端口 {port} 与核心端口冲突 / Forwarding port conflicts with core port: {port}"
        ),
    )
}

pub(super) fn campus_conflicts_with_core(
    port: u16,
    saved: &EngineConfig,
    live: &EngineStatus,
) -> bool {
    [saved.mixed_port, saved.controller_port].contains(&port)
        || (live.running && [live.mixed_port, live.controller_port].contains(&port))
}

async fn pick(
    preferred: u16,
    label: &str,
    helper: bool,
    reserved: &[u16],
    warnings: &mut Vec<String>,
) -> CmdResult<u16> {
    let mut reason = String::new();
    for port in preferred..=preferred.saturating_add(50) {
        let result = if reserved.contains(&port) {
            Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "本次连接的另一个端口 / Reserved by this connection",
            ))
        } else {
            available(port, helper).await
        };
        match result {
            Ok(()) => {
                if port != preferred {
                    warnings.push(format!("{label} {preferred} 暂不可用，改用 {port}；原因 / Unavailable, using {port}: {reason}。未确认属于其他软件 / Owner not identified"));
                }
                return Ok(port);
            }
            Err(err) if port == preferred => reason = err.to_string(),
            Err(_) => {}
        }
    }
    Err(CommandError::new(
        "port",
        format!("{label} {preferred} 及邻近端口不可用 / No available port: {reason}"),
    ))
}

/// 没有人监听，却绑定不了。macOS 会把 root 用过的端口对普通用户多保留约 30 秒，
/// 从「所有软件」换成「只有浏览器」时就会遇到。
pub(super) async fn lingering(port: u16) -> bool {
    available(port, false).await.is_err() && available(port, true).await.is_ok()
}

pub(super) async fn available(port: u16, helper: bool) -> io::Result<()> {
    available_at(([127, 0, 0, 1], port).into(), helper).await
}

pub(super) async fn available_at(addr: std::net::SocketAddr, helper: bool) -> io::Result<()> {
    // 别的线程启动子进程的瞬间会继承探测用的监听，几毫秒后消失。连续几次都被占用才算数。
    for _ in 0..5 {
        if check(addr, helper).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    check(addr, helper).await
}

async fn check(addr: std::net::SocketAddr, helper: bool) -> io::Result<()> {
    // 通配监听和回环监听可能允许同时绑定，要先试着连接。绑定探测本身会短暂监听，必须放在后面。
    let mut target = addr;
    if addr.ip().is_unspecified() {
        target.set_ip(match addr {
            std::net::SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            std::net::SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    match tokio::time::timeout(
        Duration::from_millis(100),
        tokio::net::TcpStream::connect(target),
    )
    .await
    {
        Ok(Err(err)) if err.kind() == io::ErrorKind::ConnectionRefused => {}
        Ok(Ok(_)) => {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "检测到 TCP 监听 / TCP listener detected",
            ))
        }
        Ok(Err(err)) => return Err(err),
        // Windows 的空闲端口常常不及时返回拒绝，由下面的绑定结果决定。
        Err(_) if cfg!(windows) => {}
        Err(_) => return Err(io::ErrorKind::TimedOut.into()),
    }
    // 仅 Unix 提权核心可以忽略当前用户的绑定权限。
    if cfg!(unix) && helper {
        return Ok(());
    }
    crate::platform::probe_tcp_listener(addr)
}

/// 选择不与本次其余入口冲突的随机回环端口。禁止动外部复用服务。
pub(super) fn free_port(reserved: &[u16]) -> CmdResult<u16> {
    for _ in 0..128 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|err| CommandError::new("port", err.to_string()))?;
        let port = listener.local_addr()?.port();
        if !reserved.contains(&port) {
            return Ok(port);
        }
    }
    Err(CommandError::new(
        "port",
        "没有可用端口 / No available port",
    ))
}

async fn replacement(port: u16, avoid: &[u16]) -> CmdResult<u16> {
    if port != 0 {
        for next in (port..=port.saturating_add(50)).skip(1) {
            if !avoid.contains(&next) && available(next, false).await.is_ok() {
                return Ok(next);
            }
        }
    }
    free_port(avoid)
}

async fn adjust(
    config: &mut labvpn_core::AppConfig,
    all: bool,
    owned: [Option<u16>; 4],
) -> CmdResult<Vec<String>> {
    let dual = config.dual_campus();
    let first = &mut config.campus_vpn;
    let second = &mut config.tongji_vpn;
    let mut reserved = vec![
        first
            .port_forwarding
            .as_ref()
            .and_then(|p| p.bind_port())
            .unwrap_or(0),
        super::helper::default_port(),
    ];
    if first.enabled && !first.managed {
        reserved.push(first.socks_port);
    }
    if dual && !second.managed {
        reserved.push(second.socks_port);
    }
    let mut avoid = vec![
        first.socks_port,
        second.socks_port,
        config.engine.mixed_port,
        config.engine.controller_port,
    ];
    avoid.extend(owned.into_iter().flatten());
    avoid.extend(&reserved);
    let mut notices = vec![];
    for (index, (port, eligible, label)) in [
        (&mut config.engine.mixed_port, all, "混合端口 / Mixed port"),
        (
            &mut config.engine.controller_port,
            all,
            "控制端口 / Controller port",
        ),
        (
            &mut first.socks_port,
            first.enabled && first.managed,
            "校内端口 / Campus port",
        ),
        (
            &mut second.socks_port,
            dual && second.managed,
            "同济端口 / Tongji port",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if eligible
            && (reserved.contains(port)
                || *port == 0
                || (owned[index] != Some(*port) && available(*port, false).await.is_err()))
        {
            let next = match replacement(*port, &avoid).await {
                Ok(port) => port,
                // 自动模式交给管理器回报 portBusy，仍允许其余出口连接。
                Err(_) if !all => continue,
                Err(err) => return Err(err),
            };
            notices.push(format!(
                "{label} {port} 不可用，已换为 {next} / Changed to {next}"
            ));
            *port = next;
            avoid.push(next);
        }
        if eligible || index < 2 {
            reserved.push(*port);
        }
    }
    Ok(notices)
}

/// 持有连接锁，跳过仍由当前管理器持有的监听器；保存成功后再交给生成器。
pub(super) async fn prepare(
    state: &crate::state::AppState,
    all: bool,
) -> CmdResult<(labvpn_core::AppConfig, Vec<String>)> {
    let engine = state.engine.status().await;
    let owned = [
        engine.running.then_some(engine.mixed_port),
        engine.running.then_some(engine.controller_port),
        state.vpn.owned_port().await,
        state.tongji.owned_port().await,
    ];
    let _profiles = state.subscription_operation.lock().await;
    let mut config = state.config_snapshot();
    let notices = adjust(&mut config, all, owned).await?;
    if !notices.is_empty() {
        state.save_config(config.clone())?;
        for notice in &notices {
            state.logs.info("ports", notice);
        }
    }
    Ok((config, notices))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn repair_respects_owners_and_both_campuses() {
        let busy = (0..4)
            .map(|_| std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap())
            .collect::<Vec<_>>();
        let [a, b, c, d] = std::array::from_fn(|i| busy[i].local_addr().unwrap().port());
        let mut cfg = labvpn_core::AppConfig::default();
        cfg.engine.mixed_port = a;
        cfg.engine.controller_port = b;
        cfg.campus_vpn.socks_port = c;
        cfg.campus_vpn.enabled = true;
        cfg.tongji_vpn.enabled = true;
        cfg.tongji_vpn.socks_port = d;
        let mut copy = cfg.clone();
        assert_eq!(adjust(&mut copy, false, [None; 4]).await.unwrap().len(), 2);
        assert_ne!(copy.campus_vpn.socks_port, copy.tongji_vpn.socks_port);
        assert_eq!(copy.engine.mixed_port, a);
        assert!(adjust(&mut cfg, true, [Some(a), Some(b), Some(c), Some(d)])
            .await
            .unwrap()
            .is_empty());
        cfg.campus_vpn.managed = false;
        assert_eq!(adjust(&mut cfg, true, [None; 4]).await.unwrap().len(), 3);
        assert_eq!(cfg.campus_vpn.socks_port, c);
    }

    #[tokio::test]
    async fn replacement_skips_reserved_ports_then_falls_back() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let reserved = (port..=port.saturating_add(50)).collect::<Vec<_>>();
        let random = replacement(port, &reserved).await.unwrap();
        assert!(!reserved.contains(&random));
        if let Some(next) = port.checked_add(2) {
            if available(next, false).await.is_ok() {
                assert_eq!(replacement(port, &[port + 1]).await.unwrap(), next);
            }
        }
    }

    /// 子进程在 exec 之前会短暂继承探测用的监听，不能因此把空闲端口判为占用。
    #[cfg(unix)]
    #[tokio::test]
    async fn launching_processes_does_not_make_a_free_port_look_busy() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let port = free_port(&[]).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let spawners: Vec<_> = (0..3)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let _ = std::process::Command::new("/usr/bin/true").status();
                    }
                })
            })
            .collect();
        let mut busy = 0;
        for _ in 0..400 {
            busy += usize::from(available(port, false).await.is_err());
        }
        stop.store(true, Ordering::Relaxed);
        for spawner in spawners {
            spawner.join().unwrap();
        }
        assert_eq!(busy, 0, "空闲端口被误判为占用的次数");
    }

    #[tokio::test]
    async fn active_listener_is_unavailable_in_both_modes() {
        let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let port = addr.port();
        assert!(available_at(addr, false).await.is_err());
        assert!(available(port, true).await.is_err());
        assert!(available(port, false).await.is_err());
    }

    #[tokio::test]
    async fn closed_listener_is_reused_without_incrementing() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (_, controller, warnings) = choose(port, port, None, None, None, true, false)
            .await
            .unwrap();
        assert_ne!(port, controller, "同次连接的端口不能重复");
        assert_eq!(warnings.len(), 1);
        assert!(!warnings[0].contains("已被其他程序占用"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn closed_tcp_connection_is_not_a_listener() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut server, _) = listener.accept().await.unwrap();
        // 服务端主动关闭后可能保留 TIME_WAIT，但已经不再提供监听服务。
        server.shutdown().await.unwrap();
        client.read_to_end(&mut Vec::new()).await.unwrap();
        drop(client);
        drop(server);
        drop(listener);
        assert!(available(address.port(), true).await.is_ok());
    }

    #[tokio::test]
    async fn busy_mixed_port_fails_without_switching_client_port() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        for (helper, follow) in [(true, false), (false, true)] {
            let error = choose(port, port, None, None, None, helper, follow)
                .await
                .unwrap_err();
            assert!(error.message.contains(&format!("127.0.0.1:{port}")));
        }
    }

    // 现有连接占着的本机端口没有人监听，在 Linux 上也绑定不了，与 macOS 保留 root 端口时相同。
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn port_held_by_the_system_is_avoided_only_when_the_proxy_follows() {
        let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let held = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let port = held.local_addr().unwrap().port();
        let controller = free_port(&[port]).unwrap();
        assert!(lingering(port).await);
        let (mixed, _, warnings) = choose(port, controller, None, None, None, false, true)
            .await
            .unwrap();
        assert_ne!(mixed, port);
        assert_eq!(warnings.len(), 1);
        assert!(choose(port, controller, None, None, None, false, false)
            .await
            .is_err());
        let (mixed, ..) = choose(port, controller, None, None, None, true, false)
            .await
            .unwrap();
        assert_eq!(mixed, port);
    }

    #[tokio::test]
    async fn controller_fallback_reserves_mixed_and_campus_ports() {
        let mixed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mixed = mixed_listener.local_addr().unwrap().port();
        drop(mixed_listener);
        // 测试配置内保留的连续端口，不依赖系统按什么顺序分配临时端口。
        let campus = if [18000, 18001, 18002].contains(&mixed) {
            19000
        } else {
            18000
        };
        let (_, controller, warnings) = choose(
            mixed,
            campus,
            Some(campus),
            Some(campus + 1),
            Some(campus + 2),
            true,
            false,
        )
        .await
        .unwrap();
        assert_ne!(mixed, controller);
        assert!(controller > campus + 2);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn identifies_the_effective_core_port_after_control_fallback() {
        let config = EngineConfig::default();
        let mut live = EngineStatus::idle(config.mixed_port, config.controller_port + 1);
        live.running = true;
        assert!(campus_conflicts_with_core(
            live.controller_port,
            &config,
            &live
        ));
        assert!(campus_conflicts_with_core(
            config.mixed_port,
            &config,
            &live
        ));
        live.running = false;
        assert!(!campus_conflicts_with_core(
            live.controller_port,
            &config,
            &live
        ));
    }

    #[tokio::test]
    async fn exhausted_range_fails_instead_of_starting_on_busy_port() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let reserved: Vec<_> = (port..=port.saturating_add(50)).collect();
        assert!(pick(port, "test", true, &reserved, &mut Vec::new())
            .await
            .is_err());
    }
}
