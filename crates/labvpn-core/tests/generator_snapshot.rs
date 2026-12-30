use std::collections::BTreeMap;
use std::sync::Arc;

use labvpn_core::config::{defaults, AppConfig, CampusVpnProtocol, RoutingPreset};
use labvpn_core::generator::{generate, ProfileSource, RuntimeContext};
use labvpn_core::rules::import::{self, ImportError, Issue, Outlet};
use labvpn_core::rules::matcher::match_target;
use labvpn_core::rules::{names, providers};

const RULE_SET: &str = "https://example.org/source.list";

#[test]
fn filtering_notices_only_changes_the_provider_filter() {
    let mut config = AppConfig::default();
    config.subscription.enabled = true;
    config.subscription.url = "https://example.invalid/profile".into();
    config.subscription.update_interval_hours = 8;
    let render = |profile| {
        let ctx = RuntimeContext {
            profile,
            ..Default::default()
        };
        let generated = generate(&config, &ctx).unwrap();
        serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&generated.yaml).unwrap()
    };
    let mut expected = render(ProfileSource::Remote);
    let provider = &mut expected["proxy-providers"]["sub"];
    assert_eq!(provider["type"], "http");
    assert_eq!(provider["interval"], 8 * 3600);
    assert!(provider.get("exclude-filter").is_none());
    provider["exclude-filter"] = labvpn_core::subscription::notice_filter().into();
    assert_eq!(render(ProfileSource::RemoteFiltered), expected);
}

#[test]
fn dual_campus_preserves_fudan_and_routes_specific_tongji_resources() {
    let mut config = AppConfig::default();
    config.tongji_vpn.enabled = true;
    config.tongji_vpn.username = "test".into();
    config.tongji_vpn.domains = vec!["extra.example.org".into()];
    config.routing.custom_rules_high_priority = true;
    config.routing.custom_rules = vec![
        format!("IP-CIDR,10.2.3.4/32,{},no-resolve", names::GROUP_TONGJI),
        "DOMAIN,vpn.tongji.cn,REJECT".into(),
    ];
    let mut ctx = RuntimeContext {
        vpn_configured: true,
        vpn_running: true,
        tongji_running: true,
        tun_available: true,
        vpn_server_ips: vec!["192.0.2.10".into(), "2001:db8::1".into()],
        local_subnets: vec!["10.77.5.0/24".into()],
        ..Default::default()
    };
    ctx.campus_routes.domains = vec!["resource.example.org".into(), "fudan.edu.cn".into()];
    ctx.campus_routes.cidrs = vec!["0.0.0.0/0".into(), "10.77.0.0/16".into()];
    for preset in [
        RoutingPreset::Smart,
        RoutingPreset::Minimal,
        RoutingPreset::Strict,
    ] {
        config.routing.preset = preset;
        for on_campus in [false, true] {
            ctx.on_campus = on_campus;
            let generated = generate(&config, &ctx).unwrap();
            let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated.yaml).unwrap();
            assert_eq!(yaml["proxies"][0]["port"], config.campus_vpn.socks_port);
            assert_eq!(yaml["proxies"][1]["port"], config.tongji_vpn.socks_port);
            assert!(generated.yaml.contains("2001:db8::1/128"));
            assert!(yaml["dns"]["nameserver-policy"]["vpn.tongji.cn"].is_sequence());
            assert!(yaml["dns"]["nameserver-policy"]["+.tongji.edu.cn"].is_null());
            let plan = generated.plan;
            let mut payloads = providers::builtin_payloads().unwrap();
            payloads.extend(plan.providers.iter().filter_map(|p| p.inline_payload()));
            for (host, expected) in [
                ("vpn.tongji.cn", names::DIRECT),
                ("vpn.fudan.edu.cn", names::DIRECT),
                ("uis.fudan.edu.cn", names::DIRECT),
                ("192.0.2.10", names::DIRECT),
                ("lab.fudan.edu.cn", names::GROUP_CAMPUS),
                ("10.203.8.198", names::GROUP_CAMPUS),
                ("10.2.3.4", names::GROUP_TONGJI),
                ("agi.tongji.edu.cn", names::GROUP_TONGJI),
                ("extra.example.org", names::GROUP_TONGJI),
                ("resource.example.org", names::GROUP_TONGJI),
                ("100.64.135.42", names::GROUP_TONGJI),
                ("100.65.0.1", names::DIRECT),
                ("10.77.1.5", names::GROUP_TONGJI),
                ("10.77.5.6", names::DIRECT),
                ("192.168.22.1", names::DIRECT),
                ("172.16.0.1", names::DIRECT),
            ] {
                assert_eq!(
                    match_target(host, &plan, &payloads).outbound,
                    expected,
                    "{preset:?} {host}"
                );
            }
            let group =
                |name| plan.groups.iter().find(|g| g.name == name).unwrap().members[0].clone();
            assert_eq!(group(names::GROUP_TONGJI), names::PROXY_TONGJI);
            assert_eq!(
                group(names::GROUP_CAMPUS),
                if on_campus {
                    names::DIRECT
                } else {
                    names::PROXY_FDU
                }
            );
        }
    }
}

#[test]
fn dual_campus_only_blocks_the_unavailable_school() {
    let mut config = AppConfig::default();
    config.tongji_vpn.enabled = true;
    config.tongji_vpn.managed = false;
    for (fudan, tongji, on_campus, expected_fudan, expected_tongji) in [
        (false, true, false, names::REJECT, names::PROXY_TONGJI),
        (true, false, false, names::PROXY_FDU, names::REJECT),
        (false, false, false, names::REJECT, names::REJECT),
        (false, true, true, names::DIRECT, names::PROXY_TONGJI),
    ] {
        let ctx = RuntimeContext {
            vpn_configured: true,
            vpn_running: fudan,
            tongji_running: tongji,
            on_campus,
            ..Default::default()
        };
        let generated = generate(&config, &ctx).unwrap();
        assert!(!generated
            .warnings
            .iter()
            .any(|line| line.contains("VPN 尚未连接")));
        let plan = generated.plan;
        let group = |name| plan.groups.iter().find(|g| g.name == name).unwrap().members[0].as_str();
        assert_eq!(group(names::GROUP_CAMPUS), expected_fudan);
        assert_eq!(group(names::GROUP_TONGJI), expected_tongji);
    }
}

#[test]
fn dual_campus_is_opt_in_and_validates_isolated_ports_and_credentials() {
    let mut config =
        AppConfig::migrate_json(serde_json::json!({"campusVpn":{"enabled":true}})).unwrap();
    assert!(!config.dual_campus());
    config.tongji_vpn.enabled = true;
    assert!(config
        .errors()
        .iter()
        .any(|issue| issue.field == "tongjiVpn.username"));
    config.tongji_vpn.managed = false;
    assert!(!config
        .errors()
        .iter()
        .any(|issue| issue.field.starts_with("tongjiVpn")));
    let second = config.tongji_vpn.connection();
    assert_ne!(second.password_key(), config.campus_vpn.password_key());
    assert!(second.port_forwarding.is_none() && second.totp_secret_ref.is_none());
    for port in [
        0,
        config.engine.mixed_port,
        config.engine.controller_port,
        config.campus_vpn.socks_port,
    ] {
        config.tongji_vpn.socks_port = port;
        assert!(config
            .errors()
            .iter()
            .any(|issue| issue.field == "tongjiVpn.socksPort"));
    }
    config.campus_vpn.enabled = false;
    assert!(!config.dual_campus());
    let yaml = generate(&config, &RuntimeContext::default()).unwrap().yaml;
    assert!(!yaml.contains(names::GROUP_TONGJI));
}

#[test]
fn tongji_shared_subnet_beats_lan_but_respects_local_and_manual_routes() {
    let mut config = AppConfig::default();
    config.campus_vpn.enabled = true;
    config.campus_vpn.server = defaults::TONGJI_VPN_SERVER.into();
    config.campus_vpn.protocol = CampusVpnProtocol::MotionPro;
    config.routing.custom_rules_high_priority = true;
    config.routing.custom_rules = vec!["IP-CIDR,100.64.150.10/32,REJECT,no-resolve".into()];
    let mut ctx = RuntimeContext {
        vpn_configured: true,
        vpn_running: true,
        local_subnets: vec!["100.64.140.0/24".into()],
        ..Default::default()
    };
    let payloads = providers::builtin_payloads().unwrap();
    // 校内服务器使用共享地址空间。校内、局域网、手写规则的优先级不能颠倒。
    for preset in [
        RoutingPreset::Smart,
        RoutingPreset::Minimal,
        RoutingPreset::Strict,
    ] {
        config.routing.preset = preset;
        for routes in [vec![], vec!["0.0.0.0/0".to_string()]] {
            ctx.campus_routes.cidrs = routes;
            let plan = generate(&config, &ctx).unwrap().plan;
            for (ip, expected) in [
                ("100.64.127.255", names::DIRECT),
                ("100.64.128.0", names::GROUP_CAMPUS),
                ("100.64.135.42", names::GROUP_CAMPUS),
                ("100.64.140.10", names::DIRECT),
                ("100.64.150.10", names::REJECT),
                ("100.64.255.255", names::GROUP_CAMPUS),
                ("100.65.0.0", names::DIRECT),
            ] {
                assert_eq!(
                    match_target(ip, &plan, &payloads).outbound,
                    expected,
                    "{preset:?} {ip}"
                );
            }
        }
    }
}

#[test]
fn shared_subnet_exception_only_applies_to_tongji_split_routing() {
    let mut config = AppConfig::default();
    let payloads = providers::builtin_payloads().unwrap();
    for (server, enabled, preset) in [
        (defaults::VPN_SERVER, true, RoutingPreset::Smart),
        ("vpn.example.edu", true, RoutingPreset::Smart),
        (defaults::TONGJI_VPN_SERVER, false, RoutingPreset::Smart),
        (defaults::TONGJI_VPN_SERVER, true, RoutingPreset::Global),
        (defaults::TONGJI_VPN_SERVER, true, RoutingPreset::Direct),
    ] {
        config.campus_vpn.server = server.into();
        config.campus_vpn.enabled = enabled;
        config.routing.preset = preset;
        let ctx = RuntimeContext {
            vpn_configured: enabled,
            vpn_running: enabled,
            ..Default::default()
        };
        let plan = generate(&config, &ctx).unwrap().plan;
        assert_eq!(
            match_target("100.64.135.42", &plan, &payloads).outbound,
            names::DIRECT,
            "{server} {enabled} {preset:?}"
        );
    }
}

/// 全局代理用规则指定出口，避免 mihomo 内置 GLOBAL 组默认直连。
#[test]
fn global_uses_the_subscription_after_loop_and_lan_exceptions() {
    let mut config = AppConfig::default();
    config.routing.preset = RoutingPreset::Global;
    config.routing.geo_rules = true;
    config.subscription.enabled = true;
    let context = RuntimeContext {
        profile: ProfileSource::Local,
        local_subnets: vec!["10.2.3.0/24".into()],
        ..Default::default()
    };
    let generated = generate(&config, &context).unwrap();
    let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated.yaml).unwrap();
    assert_eq!(yaml["mode"], "rule");
    assert_eq!(yaml["proxy-providers"]["sub"]["type"], "file");
    assert_eq!(yaml["rule-providers"].as_mapping().unwrap().len(), 1);
    assert_eq!(
        generated.plan.rules,
        [
            "PROCESS-NAME,mihomo,DIRECT",
            "PROCESS-NAME,mihomo.exe,DIRECT",
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            "RULE-SET,LAN,DIRECT",
            "IP-CIDR,10.2.3.0/24,DIRECT,no-resolve",
            "MATCH,🚀 代理",
        ]
    );
    assert!(!generated.warnings.iter().any(|w| w.contains("全面分流")));
}

#[test]
fn imported_school_rule_uses_the_explicit_campus_port() {
    let source = "mixed-port: 7890\nproxies:\n  - {name: school, type: socks5, server: 127.0.0.1, port: 1081}\n\
                  rules:\n  - DOMAIN,ssh.school.test,school\n  - DOMAIN,direct.test,DIRECT\n  - MATCH,REJECT\n";
    let preview = import::preview("clash.yaml", source, Outlet::Direct, &BTreeMap::new()).unwrap();
    assert_eq!(preview.rule_count, 2);
    assert!(preview.skipped.is_empty());
    assert_eq!(
        preview.profile.as_ref().unwrap().entries[0].outlet,
        Outlet::Campus
    );

    let mut config = AppConfig::default();
    config.engine.mixed_port = 7895;
    config.campus_vpn.managed = false;
    config.campus_vpn.socks_port = 1080;
    config.routing.imported_rules = preview.profile.map(Arc::new);
    let context = RuntimeContext {
        on_campus: true,
        vpn_configured: true,
        vpn_running: true,
        ..Default::default()
    };
    for (skip, first) in [(true, names::DIRECT), (false, names::PROXY_FDU)] {
        config.campus_vpn.skip_when_on_campus = skip;
        let generated = generate(&config, &context).unwrap();
        let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated.yaml).unwrap();
        assert_eq!(yaml["mixed-port"].as_u64(), Some(7895));
        assert_eq!(yaml["proxies"][0]["port"].as_u64(), Some(1080));
        assert_eq!(yaml["proxies"][0]["server"].as_str(), Some("127.0.0.1"));
        assert_eq!(yaml["proxies"][0]["type"].as_str(), Some("socks5"));
        let campus = generated
            .plan
            .groups
            .iter()
            .find(|g| g.name == names::GROUP_CAMPUS)
            .unwrap();
        assert_eq!(campus.members.first().map(String::as_str), Some(first));
        for (host, target) in [
            ("ssh.school.test", names::GROUP_CAMPUS),
            ("direct.test", names::DIRECT),
            ("unlisted.test", names::REJECT),
        ] {
            assert_eq!(match_target(host, &generated.plan, &[]).outbound, target);
        }
    }
}

#[test]
fn imports_shadowrocket_without_sensitive_sections_and_keeps_order() {
    let source = format!(
        "\u{feff}[Proxy]\nnode=hysteria2,example.org,443,password=private\n\
        [Proxy Group]\nStreaming=select,DIRECT,PROXY,policy-select-name=PROXY\n\
        Apple=select,PROXY,DIRECT,policy-select-name=DIRECT\n\
        [Rule]\nRULE-SET,{RULE_SET},STREAMING\nHOST,apple.example,Apple\n\
        IP-CIDR,203.0.113.1/24,DIRECT,no-resolve\nURL-REGEX,secret,REJECT\n\
        FINAL,PROXY\nDOMAIN-SUFFIX,ignored.example,REJECT\n\
        [Other-Section]\nDOMAIN-SUFFIX,also-ignored.example,REJECT\n\
        [MITM]\nsecret=private"
    );
    let sets = BTreeMap::from([(
        RULE_SET.into(),
        "HOST,video.example,Original\nHOST-SUFFIX,video-cdn.example,Original\nIP6-CIDR,2001:db8::1/32,Original,no-resolve\nUSER-AGENT,Private*,Original\n".into(),
    )]);
    assert_eq!(import::referenced_sets(&source).unwrap(), vec![RULE_SET]);
    let preview = import::preview("demo.conf", &source, Outlet::Direct, &sets).unwrap();
    assert_eq!((preview.rule_count, preview.set_count), (5, 1));
    assert_eq!(preview.skipped[0].reason, Issue::UnsupportedRule);
    assert_eq!(preview.skipped[0].count, 2);
    assert_eq!(preview.skipped[1].reason, Issue::AfterFallback);
    let profile = preview.profile.unwrap();
    assert!(profile.valid());
    assert_eq!(profile.fallback, Some(Outlet::Proxy));
    assert_eq!(profile.entries[1].outlet, Outlet::Direct);
    assert_eq!(
        profile.entries[2].matchers,
        ["IP-CIDR,203.0.113.0/24,no-resolve"]
    );
    let json = serde_json::to_string(&profile).unwrap();
    assert!(!json.contains("private") && !json.contains(RULE_SET));

    let mut config = AppConfig::default();
    config
        .routing
        .custom_rules
        .push("DOMAIN,manual.example,REJECT".into());
    config.routing.imported_rules = Some(Arc::new(profile));
    let generated = generate(&config, &RuntimeContext::default()).unwrap();
    assert_eq!(generated.plan.rules.last().unwrap(), "MATCH,🚀 代理");
    assert!(generated.yaml.contains("type: inline"));
    assert!(!generated.yaml.contains(RULE_SET));
    let pos = |prefix: &str| {
        generated
            .plan
            .rules
            .iter()
            .position(|r| r.starts_with(prefix))
            .unwrap()
    };
    assert!(pos("RULE-SET,FDUDomain") < pos("DOMAIN,manual.example"));
    assert!(pos("DOMAIN,manual.example") < pos("RULE-SET,LabVPNImport0"));
    assert!(pos("RULE-SET,LabVPNImport0") < pos("DOMAIN,apple.example"));
    let layout = generated.plan.imported.as_ref().unwrap();
    assert_eq!(
        layout.rules,
        pos("RULE-SET,LabVPNImport0")..pos("RULE-SET,LabVPNImport0") + 3
    );
    assert_eq!(layout.condition_count, 5);
    assert_eq!(layout.fallback, Some(Outlet::Proxy));
    let payloads: Vec<_> = generated
        .plan
        .providers
        .iter()
        .filter_map(|provider| provider.inline_payload())
        .collect();
    for (host, outlet) in [
        ("video.example", "🚀 代理"),
        ("apple.example", "DIRECT"),
        ("203.0.113.12", "DIRECT"),
    ] {
        assert_eq!(
            match_target(host, &generated.plan, &payloads).outbound,
            outlet
        );
    }
}

#[test]
fn accepts_yaml_payload_and_plain_file_and_rejects_raw_yaml() {
    let text = "payload:\n  - '+.example.org'\n  - '2001:db8::/32'\n  - 'DOMAIN-KEYWORD,sample'\n";
    let preview = import::preview("payload.yaml", text, Outlet::Reject, &BTreeMap::new()).unwrap();
    assert_eq!(preview.rule_count, 3);
    assert!(preview
        .profile
        .unwrap()
        .entries
        .iter()
        .all(|entry| entry.outlet == Outlet::Reject));
    let text = "DOMAIN-SUFFIX,example.org,DIRECT\n198.51.100.4\nMATCH,PROXY\n";
    let preview = import::preview("rules.list", text, Outlet::Proxy, &BTreeMap::new()).unwrap();
    assert_eq!(preview.rule_count, 2);
    assert_eq!(
        preview.profile.unwrap().entries[1].matchers[0],
        "IP-CIDR,198.51.100.4/32"
    );
    assert!(matches!(
        import::preview(
            "not.conf",
            "[General]\nserver=x",
            Outlet::Proxy,
            &BTreeMap::new()
        ),
        Err(ImportError::InvalidFormat)
    ));
}

#[test]
fn reports_unknown_outlet_and_never_resolves_network_or_local_references_itself() {
    let text = "[Proxy Group]\nLoop=select,loop\n[Rule]\nRULE-SET,file:///tmp/private,PROXY\n\
        DOMAIN,corp.example,Loop\nFINAL,Unknown\nDOMAIN,after.example,DIRECT\n";
    let preview = import::preview("rules.conf", text, Outlet::Proxy, &BTreeMap::new()).unwrap();
    assert!(preview.profile.is_none());
    assert_eq!(preview.skipped.iter().map(|r| r.count).sum::<usize>(), 4);
    assert!(!serde_json::to_string(&preview)
        .unwrap()
        .contains("file:///"));
}

#[test]
fn campus_sso_and_gateways_always_bypass_proxy_fake_ip_and_campus_dns() {
    let config = AppConfig::default();
    let off_campus_no_vpn = RuntimeContext {
        on_campus: false,
        vpn_configured: true,
        vpn_running: false,
        ..Default::default()
    };
    let generated = generate(&config, &off_campus_no_vpn).unwrap();
    let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(&generated.yaml).unwrap();
    let policy = yaml["dns"]["nameserver-policy"].as_mapping().unwrap();
    assert!(!policy.contains_key(serde_yaml_ng::Value::String("+.fudan.edu.cn".into())));
    for host in [
        "uis.fudan.edu.cn",
        "id.fudan.edu.cn",
        "vpn.fudan.edu.cn",
        "stuvpn.fudan.edu.cn",
    ] {
        assert_eq!(
            match_target(host, &generated.plan, &[]).outbound,
            names::DIRECT
        );
        assert!(yaml["dns"]["fake-ip-filter"]
            .as_sequence()
            .unwrap()
            .contains(&serde_yaml_ng::Value::String(host.into())));
        assert_eq!(
            policy[serde_yaml_ng::Value::String(host.into())],
            serde_yaml_ng::Value::Sequence(vec![
                serde_yaml_ng::Value::String("223.5.5.5".into()),
                serde_yaml_ng::Value::String("119.29.29.29".into()),
            ])
        );
    }
}
