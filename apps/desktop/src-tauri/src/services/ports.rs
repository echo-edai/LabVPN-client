//! 按核心的实际运行权限选择 TCP 端口。

use std::io;
#[cfg(unix)]
use std::{net::SocketAddr, time::Duration};

use labvpn_core::config::EngineConfig;

use crate::dto::EngineStatus;
use crate::error::{CmdResult, CommandError};

/// 混合端口是客户端入口，只允许内部控制端口在冲突时换号。
pub(super) async fn choose(
    mixed: u16,
    controller: u16,
    campus_socks: Option<u16>,
    campus_forward: Option<u16>,
    tongji_socks: Option<u16>,
    helper: bool,
) -> CmdResult<(u16, Vec<String>)> {
    if campus_socks == Some(mixed) || tongji_socks == Some(mixed) {
        return Err(campus_port_conflict(mixed));
    }
    if campus_forward == Some(mixed) {
        return Err(forward_port_conflict(mixed));
    }
    available(mixed, helper).await.map_err(|err| {
        CommandError::new(
            "port",
            format!("混合代理端口 127.0.0.1:{mixed} 不可用，请释放或在设置中修改 / Mixed proxy port is unavailable; free it or change it in Settings: {err}"),
        )
    })?;
    let mut warnings = Vec::new();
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
    Ok((controller, warnings))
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

async fn available(port: u16, helper: bool) -> io::Result<()> {
    #[cfg(unix)]
    if helper {
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        // 只确认是否有活跃 TCP 监听；TIME_WAIT 和普通用户的权限不等于监听占用。
        return match tokio::time::timeout(
            Duration::from_millis(200),
            tokio::net::TcpStream::connect(address),
        )
        .await
        {
            Ok(Err(err)) if err.kind() == io::ErrorKind::ConnectionRefused => Ok(()),
            Ok(Ok(_)) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "检测到 TCP 监听 / TCP listener detected",
            )),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "监听探测超时 / Listener probe timed out",
            )),
        };
    }
    // Windows 上没有监听也可能无法在 200ms 内返回拒绝；直接验证是否能绑定。
    #[cfg(not(unix))]
    let _ = helper;
    crate::platform::probe_local_listener(port)
}

/// 选择不与本次其余入口冲突的随机回环端口。禁止动外部复用服务。
pub(super) fn free_port(reserved: &[u16]) -> CmdResult<u16> {
    for _ in 0..32 {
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

fn adjust(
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
                || (owned[index] != Some(*port)
                    && crate::platform::probe_local_listener(*port).is_err()))
        {
            let next = match free_port(&avoid) {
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
    let notices = adjust(&mut config, all, owned)?;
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
        assert_eq!(adjust(&mut copy, false, [None; 4]).unwrap().len(), 2);
        assert_ne!(copy.campus_vpn.socks_port, copy.tongji_vpn.socks_port);
        assert_eq!(copy.engine.mixed_port, a);
        assert!(adjust(&mut cfg, true, [Some(a), Some(b), Some(c), Some(d)])
            .unwrap()
            .is_empty());
        cfg.campus_vpn.managed = false;
        assert_eq!(adjust(&mut cfg, true, [None; 4]).unwrap().len(), 3);
        assert_eq!(cfg.campus_vpn.socks_port, c);
    }

    #[tokio::test]
    async fn active_listener_is_unavailable_in_both_modes() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(available(port, true).await.is_err());
        assert!(available(port, false).await.is_err());
    }

    #[tokio::test]
    async fn closed_listener_is_reused_without_incrementing() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (controller, warnings) = choose(port, port, None, None, None, true).await.unwrap();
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
        let error = choose(port, port, None, None, None, true)
            .await
            .unwrap_err();
        assert!(error.message.contains(&format!("127.0.0.1:{port}")));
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
        let (controller, warnings) = choose(
            mixed,
            campus,
            Some(campus),
            Some(campus + 1),
            Some(campus + 2),
            true,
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
