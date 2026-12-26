//! 分流规则模型与规则计划构建。
//!
//! 规则顺序即优先级，由 [`build`] 唯一生成。前端只展示与编辑「自定义片段」。
//! 详细设计见 `docs/RULES.md`。

pub mod custom;
pub mod import;
pub mod matcher;
pub mod presets;
pub mod providers;

use serde::{Deserialize, Serialize};

use crate::campus::{CampusRoutes, School, TONGJI_DOMAIN};
use crate::config::{defaults, AppConfig, NodeSelectionMode, RoutingPreset};
use crate::util;
use providers::enhanced_providers;
use providers::{
    comprehensive_providers, ProviderSpec, AD_BLOCK, CAMPUS_GATEWAY, CHINA_DOMAIN_FALLBACK,
    FDU_DOMAIN, FDU_IP, LAN, META_ADS, META_AI, META_ANTHROPIC, META_CN, META_CN_IP, META_NOT_CN,
    META_OPENAI, PROXY_SERVICES,
};

/// 固定名称常量（mihomo 配置与前端同源）。
pub mod names {
    /// 国外流量总出口（订阅）
    pub const GROUP_PROXY: &str = "🚀 代理";
    /// 延迟自动择优
    pub const GROUP_AUTO: &str = "♻️ 自动选择";
    /// 校内分流组（DIRECT / FDU VPN 切换）
    pub const GROUP_CAMPUS: &str = "🎓 校内";
    /// 双校模式的同济分流组。
    pub const GROUP_TONGJI: &str = "🎓 同济";
    /// 双校模式的同济 SOCKS5 出口。
    pub const PROXY_TONGJI: &str = "🏫 同济 VPN";
    /// SSH 出站组
    pub const GROUP_SSH: &str = "🐧 SSH 转发";
    /// 广告拦截组
    pub const GROUP_ADBLOCK: &str = "🛑 广告拦截";
    /// 兜底组
    pub const GROUP_FINAL: &str = "🐟 漏网之鱼";
    /// 校内 VPN 出口（mihomo proxy 名）
    pub const PROXY_FDU: &str = "🏫 校内 VPN";
    /// 直连
    pub const DIRECT: &str = "DIRECT";
    /// 拒绝
    pub const REJECT: &str = "REJECT";
    /// 订阅 proxy-provider 名称
    pub const PROVIDER_SUB: &str = "sub";

    /// SSH 出口代理名：`🖥 SSH-<host>`
    pub fn ssh_proxy_name(host: &str) -> String {
        format!("🖥 SSH-{host}")
    }

    /// 全部内置代理组名称
    pub fn all_groups() -> Vec<String> {
        vec![
            GROUP_PROXY.to_string(),
            GROUP_AUTO.to_string(),
            GROUP_CAMPUS.to_string(),
            GROUP_TONGJI.to_string(),
            GROUP_SSH.to_string(),
            GROUP_ADBLOCK.to_string(),
            GROUP_FINAL.to_string(),
        ]
    }
}

/// 代理组类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupKind {
    /// 手动选择
    Select,
    /// 延迟自动测试
    UrlTest,
    /// 主备回退
    Fallback,
}

impl GroupKind {
    /// mihomo 配置值
    pub fn as_mihomo(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::UrlTest => "url-test",
            Self::Fallback => "fallback",
        }
    }
}

/// 生成到 mihomo 配置中的代理组规格。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSpec {
    /// 组名
    pub name: String,
    /// 类型
    pub kind: GroupKind,
    /// 固定成员
    pub members: Vec<String>,
    /// 引用的 proxy-provider
    pub providers: Vec<String>,
    /// 健康检查 URL（url-test/fallback）
    pub url: Option<String>,
    /// 测速间隔（秒）
    pub interval: u32,
    /// 容差（毫秒）
    pub tolerance: u32,
}

impl GroupSpec {
    /// select 组。
    pub fn select(name: impl Into<String>, members: &[&str]) -> Self {
        Self {
            name: name.into(),
            kind: GroupKind::Select,
            members: members.iter().map(|member| (*member).to_string()).collect(),
            providers: Vec::new(),
            url: None,
            interval: 0,
            tolerance: 0,
        }
    }

    /// 带 provider 的 select 组。
    pub fn select_with_providers(
        name: impl Into<String>,
        members: &[&str],
        providers: &[&str],
    ) -> Self {
        let mut spec = Self::select(name, members);
        spec.providers = providers
            .iter()
            .map(|provider| (*provider).to_string())
            .collect();
        spec
    }

    /// url-test 组。
    pub fn url_test(
        name: impl Into<String>,
        providers: &[&str],
        url: &str,
        interval: u32,
        tolerance: u32,
    ) -> Self {
        Self {
            name: name.into(),
            kind: GroupKind::UrlTest,
            members: Vec::new(),
            providers: providers
                .iter()
                .map(|provider| (*provider).to_string())
                .collect(),
            url: Some(url.to_string()),
            interval,
            tolerance,
        }
    }
}

/// 规则构建时的运行时上下文（不影响持久化配置）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleContext {
    /// 当前是否在校园网
    pub on_campus: bool,
    /// 是否配置了校内 VPN
    pub vpn_configured: bool,
    /// 校内 VPN 是否正在运行
    pub vpn_running: bool,
    /// 同济专用端口通过 SOCKS5 握手。
    pub tongji_running: bool,
    /// 校内 VPN 服务器主机名
    pub vpn_server_host: String,
    /// 校内 VPN 服务器解析出的 IP
    pub vpn_server_ips: Vec<String>,
    /// fdu-connect 进程名
    pub vpn_process_name: String,
    /// mihomo 进程名
    pub core_process_name: String,
    /// SSH 代理是否可用（启用且已绑定目标）
    pub ssh_configured: bool,
    /// 本机直连子网（自动直连，避免被 TUN/校内规则误捕获）
    pub local_subnets: Vec<String>,
    /// 订阅是否可用
    pub subscription_available: bool,
    /// 校内网关下发的资源
    pub campus_routes: CampusRoutes,
}

impl Default for RuleContext {
    fn default() -> Self {
        Self {
            on_campus: false,
            vpn_configured: false,
            vpn_running: false,
            tongji_running: false,
            vpn_server_host: String::new(),
            vpn_server_ips: Vec::new(),
            vpn_process_name: "fdu-connect".to_string(),
            core_process_name: "mihomo".to_string(),
            ssh_configured: false,
            local_subnets: Vec::new(),
            subscription_available: false,
            campus_routes: CampusRoutes::default(),
        }
    }
}

impl RuleContext {
    /// 订阅 provider 名称（仅当订阅可用时）。
    pub fn subscription_provider(&self) -> Option<&'static str> {
        self.subscription_available.then_some(names::PROVIDER_SUB)
    }
}

/// 完整规则计划：代理组 + 规则集 + 有序规则 + 警告。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePlan {
    /// 代理组
    pub groups: Vec<GroupSpec>,
    /// 规则集
    pub providers: Vec<ProviderSpec>,
    /// 有序规则
    pub rules: Vec<String>,
    /// 生成过程中的警告
    pub warnings: Vec<String>,
    /// 已编入配置的导入规则位置，供运行态核验。
    #[serde(skip)]
    pub imported: Option<ImportedRuleLayout>,
}

/// 导入档案在最终规则计划中的位置和实际编入的条件数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedRuleLayout {
    /// 导入规则在总规则表中的连续区间。
    pub rules: std::ops::Range<usize>,
    /// 展开规则集后的条件数。
    pub condition_count: usize,
    /// 已编入的档案兜底。
    pub fallback: Option<import::Outlet>,
}

impl RulePlan {
    /// 规则中引用到的全部出口名称（供自定义规则校验）。
    pub fn known_targets(&self) -> Vec<String> {
        let mut targets: Vec<String> = self.groups.iter().map(|group| group.name.clone()).collect();
        targets.push(names::DIRECT.to_string());
        targets.push(names::REJECT.to_string());
        targets.push(names::PROXY_FDU.to_string());
        targets
    }
}

/// 构建规则计划（纯函数）。
pub fn build(config: &AppConfig, ctx: &RuleContext) -> RulePlan {
    match config.routing.preset {
        RoutingPreset::Global => return single_exit(config, ctx, names::GROUP_PROXY),
        RoutingPreset::Direct => return single_exit(config, ctx, names::DIRECT),
        RoutingPreset::Smart | RoutingPreset::Minimal | RoutingPreset::Strict => {}
    }
    let mut providers = build_providers(config);
    let groups = build_groups(config, ctx);
    let known_targets: Vec<String> = groups
        .iter()
        .map(|group| group.name.clone())
        .chain([
            names::DIRECT.to_string(),
            names::REJECT.to_string(),
            names::PROXY_FDU.to_string(),
        ])
        .collect();

    let adblock_enabled = adblock_enabled(config);
    let mut rules: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    push_prelude(&mut rules, config, ctx);
    push_custom(&mut rules, &mut warnings, config, &known_targets, true);
    push_campus_before_lan(&mut rules, &mut providers, &mut warnings, config, ctx);
    push_unique(&mut rules, format!("RULE-SET,{LAN},{}", names::DIRECT));
    push_local_subnets(&mut rules, ctx);
    push_campus(&mut rules, config, ctx);
    push_ssh(&mut rules, config, ctx);
    push_custom(&mut rules, &mut warnings, config, &known_targets, false);
    let imported = push_imported(
        &mut rules,
        &mut providers,
        &mut warnings,
        config,
        &known_targets,
    );

    let preset = config.routing.preset;
    let minimal = preset == RoutingPreset::Minimal;

    if !minimal {
        if adblock_enabled {
            push_unique(
                &mut rules,
                format!("RULE-SET,{AD_BLOCK},{}", names::GROUP_ADBLOCK),
            );
            if config.routing.geo_rules {
                push_unique(
                    &mut rules,
                    format!("RULE-SET,{META_ADS},{}", names::GROUP_ADBLOCK),
                );
            }
        }
        push_foreign(&mut rules, config);
        push_china(&mut rules, config, &mut warnings);
    }

    let final_group = if let Some(target) = imported
        .as_ref()
        .and_then(|layout| layout.fallback)
        .map(import::Outlet::target)
    {
        target
    } else if minimal && !ctx.subscription_available {
        names::DIRECT
    } else {
        names::GROUP_FINAL
    };
    push_unique(&mut rules, format!("MATCH,{final_group}"));

    collect_warnings(config, ctx, &mut warnings);
    let mut plan = RulePlan {
        groups,
        providers,
        rules,
        warnings,
        imported,
    };
    plan.warnings.sort();
    plan.warnings.dedup();
    plan
}

/// 全局代理与全部直连：防环和局域网之外只有一个出口，不加载其他规则集。
fn single_exit(config: &AppConfig, ctx: &RuleContext, outbound: &str) -> RulePlan {
    let mut rules = Vec::new();
    push_prelude(&mut rules, config, ctx);
    push_unique(&mut rules, format!("RULE-SET,{LAN},{}", names::DIRECT));
    push_local_subnets(&mut rules, ctx);
    push_unique(&mut rules, format!("MATCH,{outbound}"));
    let warnings = if outbound == names::DIRECT || ctx.subscription_available {
        Vec::new()
    } else {
        vec![NO_SUBSCRIPTION.to_string()]
    };
    RulePlan {
        groups: build_groups(config, ctx),
        providers: vec![lan_provider()],
        rules,
        warnings,
        imported: None,
    }
}

fn push_imported(
    rules: &mut Vec<String>,
    providers: &mut Vec<ProviderSpec>,
    warnings: &mut Vec<String>,
    config: &AppConfig,
    targets: &[String],
) -> Option<ImportedRuleLayout> {
    let profile = config.routing.imported_rules.as_ref()?;
    if !profile.valid() {
        warnings.push("分流档案已损坏，未加载 / Invalid routing profile skipped".into());
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let start = rules.len();
    let mut condition_count = 0;
    let mut unavailable = |target: &str| {
        warnings.push(format!(
            "导入规则未启用：出口 {target} 不可用 / Imported outlet unavailable: {target}"
        ));
    };
    for (index, entry) in profile.entries.iter().enumerate() {
        let target = entry.outlet.target();
        if !targets.iter().any(|known| known == target) {
            unavailable(target);
            continue;
        }
        if let [condition] = entry.matchers.as_slice() {
            let rule = import::core_rule(condition, target);
            if seen.insert(rule.clone()) {
                rules.push(rule);
                condition_count += 1;
            }
        } else {
            let name = format!("LabVPNImport{index}");
            rules.push(format!("RULE-SET,{name},{target}"));
            condition_count += entry.matchers.len();
            providers.push(ProviderSpec::inline(name, entry.matchers.clone()));
        }
    }
    let fallback = profile.fallback.filter(|outlet| {
        let target = outlet.target();
        let enabled = targets.iter().any(|known| known == target);
        if !enabled {
            unavailable(target);
        }
        enabled
    });
    Some(ImportedRuleLayout {
        rules: start..rules.len(),
        condition_count,
        fallback,
    })
}

/// 是否启用广告拦截（严格预设强制开启）。
pub fn adblock_enabled(config: &AppConfig) -> bool {
    config.routing.adblock || config.routing.preset == RoutingPreset::Strict
}

fn lan_provider() -> ProviderSpec {
    ProviderSpec::local(LAN, "classical", "./rules/lan.yaml")
}

fn build_providers(config: &AppConfig) -> Vec<ProviderSpec> {
    let mut providers = vec![lan_provider()];
    if config.campus_vpn.school() != School::Tongji {
        providers.push(ProviderSpec::local(
            FDU_IP,
            "classical",
            "./rules/fdu-ip.yaml",
        ));
        providers.push(ProviderSpec::local(
            FDU_DOMAIN,
            "classical",
            "./rules/fdu-domain.yaml",
        ));
    }
    if adblock_enabled(config) {
        providers.push(ProviderSpec::local(
            AD_BLOCK,
            "classical",
            "./rules/adblock.yaml",
        ));
    }
    if config.routing.preset != RoutingPreset::Minimal {
        providers.push(ProviderSpec::local(
            CHINA_DOMAIN_FALLBACK,
            "classical",
            "./rules/china-domain-fallback.yaml",
        ));
        providers.push(ProviderSpec::local(
            PROXY_SERVICES,
            "classical",
            "./rules/proxy-services.yaml",
        ));
        if config.routing.geo_rules {
            providers.extend(comprehensive_providers(adblock_enabled(config)));
        }
    }
    if config.routing.enhanced_rules {
        providers.extend(enhanced_providers());
    }
    providers
}

fn build_groups(config: &AppConfig, ctx: &RuleContext) -> Vec<GroupSpec> {
    let mut groups = Vec::new();
    let has_sub = ctx.subscription_available;

    // 订阅节点选择策略（用户可配置测速 URL / 间隔 / 手动固定节点）
    let node = &config.node_selection;
    let node_test_url = {
        let url = node.test_url.trim();
        if url.is_empty() {
            defaults::NODE_TEST_URL
        } else {
            url
        }
    };
    if has_sub {
        // 自动测速组：间隔与容差来自用户配置（≤30s 由校验拦截）
        groups.push(GroupSpec::url_test(
            names::GROUP_AUTO,
            &[names::PROVIDER_SUB],
            node_test_url,
            node.interval_seconds.clamp(30, 3600) as u32,
            node.tolerance_ms.min(1000) as u32,
        ));
    }
    // 国外总出口
    if has_sub {
        match node.mode {
            NodeSelectionMode::Auto => groups.push(GroupSpec::select_with_providers(
                names::GROUP_PROXY,
                &[names::GROUP_AUTO, names::DIRECT],
                &[names::PROVIDER_SUB],
            )),
            // 手动模式：成员为空，仅引用 provider；具体节点由 App 启动后调用 API 固定
            NodeSelectionMode::Manual => groups.push(GroupSpec::select_with_providers(
                names::GROUP_PROXY,
                &[names::DIRECT],
                &[names::PROVIDER_SUB],
            )),
        }
    } else {
        groups.push(GroupSpec::select(names::GROUP_PROXY, &[names::DIRECT]));
    }

    // 校内直连仅在启用了跳过 VPN 时生效。
    let mut campus_members: Vec<&str> = Vec::new();
    if ctx.vpn_configured {
        if ctx.on_campus && config.campus_vpn.skip_when_on_campus {
            campus_members.push(names::DIRECT);
            campus_members.push(names::PROXY_FDU);
        } else {
            campus_members.push(names::PROXY_FDU);
            campus_members.push(names::DIRECT);
        }
    } else {
        campus_members.push(names::DIRECT);
    }
    if ctx.vpn_configured && config.dual_campus() {
        // 一校不可用时，只拒绝对应流量，不借道另一校。
        if !ctx.vpn_running && !(ctx.on_campus && config.campus_vpn.skip_when_on_campus) {
            campus_members.insert(0, names::REJECT);
        } else {
            campus_members.push(names::REJECT);
        }
        let second = if ctx.tongji_running {
            [names::PROXY_TONGJI, names::REJECT]
        } else {
            [names::REJECT, names::PROXY_TONGJI]
        };
        groups.push(GroupSpec::select(names::GROUP_TONGJI, &second));
    }
    groups.push(GroupSpec::select(names::GROUP_CAMPUS, &campus_members));

    // SSH 出站组
    if ctx.ssh_configured {
        let ssh_name = names::ssh_proxy_name(config.ssh_proxy.host.trim());
        groups.push(GroupSpec::select(
            names::GROUP_SSH,
            &[ssh_name.as_str(), names::DIRECT, names::GROUP_PROXY],
        ));
    }

    // 广告拦截组
    if adblock_enabled(config) {
        groups.push(GroupSpec::select(
            names::GROUP_ADBLOCK,
            &[names::REJECT, names::DIRECT],
        ));
    }

    // 有订阅时，未收录流量默认走代理。国内域名/IP 已在前面显式直连。
    let unmatched_proxy = ctx.subscription_available
        && matches!(
            config.routing.preset,
            RoutingPreset::Smart | RoutingPreset::Strict | RoutingPreset::Minimal
        );
    let final_members: &[&str] = if unmatched_proxy {
        &[names::GROUP_PROXY, names::DIRECT]
    } else {
        &[names::DIRECT, names::GROUP_PROXY]
    };
    groups.push(GroupSpec::select(names::GROUP_FINAL, final_members));

    groups
}

fn push_prelude(rules: &mut Vec<String>, config: &AppConfig, ctx: &RuleContext) {
    if ctx.vpn_configured {
        let server = ctx.vpn_server_host.trim();
        if !server.is_empty() {
            if util::parse_ip(server).is_some() {
                push_unique(
                    rules,
                    format!("IP-CIDR,{server}/32,{},no-resolve", names::DIRECT),
                );
            } else {
                push_unique(rules, format!("DOMAIN,{server},{}", names::DIRECT));
            }
        }
        for ip in &ctx.vpn_server_ips {
            push_unique(
                rules,
                if ip.contains(':') {
                    format!("IP-CIDR6,{ip}/128,{},no-resolve", names::DIRECT)
                } else {
                    format!("IP-CIDR,{ip}/32,{},no-resolve", names::DIRECT)
                },
            );
        }
        if config.dual_campus() && ctx.vpn_process_name != "fdu-connect" {
            for process in process_names("fdu-connect") {
                push_unique(rules, format!("PROCESS-NAME,{process},{}", names::DIRECT));
            }
        }
        for process in process_names(&ctx.vpn_process_name) {
            push_unique(rules, format!("PROCESS-NAME,{process},{}", names::DIRECT));
        }
        for host in config.campus_control_hosts() {
            push_unique(rules, format!("DOMAIN,{host},{}", names::DIRECT));
        }
    }
    for process in process_names(&ctx.core_process_name) {
        push_unique(rules, format!("PROCESS-NAME,{process},{}", names::DIRECT));
    }
    push_unique(
        rules,
        format!("IP-CIDR,127.0.0.0/8,{},no-resolve", names::DIRECT),
    );
}

fn process_names(process: &str) -> Vec<String> {
    let base = util::process_name(process);
    if base.is_empty() {
        return Vec::new();
    }
    vec![base.clone(), format!("{base}.exe")]
}

fn push_local_subnets(rules: &mut Vec<String>, ctx: &RuleContext) {
    let mut subnets = ctx.local_subnets.clone();
    subnets.sort();
    subnets.dedup();
    for subnet in subnets {
        let trimmed = subnet.trim();
        if trimmed.is_empty() || trimmed == "0.0.0.0/0" || trimmed == "::/0" {
            continue;
        }
        if util::parse_cidr_v4(trimmed).is_some() {
            push_unique(
                rules,
                format!("IP-CIDR,{trimmed},{},no-resolve", names::DIRECT),
            );
        } else if util::parse_cidr_v6(trimmed).is_some() {
            push_unique(
                rules,
                format!("IP-CIDR6,{trimmed},{},no-resolve", names::DIRECT),
            );
        }
    }
}

/// 校内网段可能与 LAN 重叠。优先直连本机子网，再匹配校内资源。
fn push_campus_before_lan(
    rules: &mut Vec<String>,
    providers: &mut Vec<ProviderSpec>,
    warnings: &mut Vec<String>,
    config: &AppConfig,
    ctx: &RuleContext,
) {
    if !ctx.vpn_configured {
        return;
    }
    let dual = config.dual_campus();
    let tongji = dual || config.campus_vpn.school() == School::Tongji;
    let target = if dual {
        names::GROUP_TONGJI
    } else {
        names::GROUP_CAMPUS
    };
    let payload = if dual {
        // 先按域名归属区分两校，避免先解析成同一个 10.x 地址。
        push_unique(
            rules,
            format!("RULE-SET,{FDU_DOMAIN},{}", names::GROUP_CAMPUS),
        );
        push_unique(rules, format!("DOMAIN-SUFFIX,{TONGJI_DOMAIN},{target}"));
        for domain in &config.tongji_vpn.domains {
            if util::is_domain(domain) {
                let domain = util::normalize_domain(domain);
                let suffix = domain.trim_start_matches("*.").trim_start_matches('.');
                push_unique(rules, format!("DOMAIN-SUFFIX,{suffix},{target}"));
            }
        }
        // 同济全隧道下发的整段私网不能覆盖复旦 10/8 或本地 LAN。
        ctx.campus_routes
            .matchers()
            .into_iter()
            .filter(|entry| {
                !matches!(
                    entry.as_str(),
                    "IP-CIDR,10.0.0.0/8" | "IP-CIDR,172.16.0.0/12" | "IP-CIDR,192.168.0.0/16"
                )
            })
            .collect()
    } else if config.campus_vpn.uses_gateway_routes() {
        let payload = ctx.campus_routes.matchers();
        if payload.is_empty() && ctx.vpn_running {
            warnings.push(
                "校内网关没有下发可分流的资源，请确认账号权限，或在高级设置补充校内域名 / The campus gateway returned no routable resources"
                    .to_string(),
            );
        }
        payload
    } else {
        Vec::new()
    };
    if !tongji && payload.is_empty() {
        return;
    }
    push_local_subnets(rules, ctx);
    if !payload.is_empty() {
        push_unique(rules, format!("RULE-SET,{CAMPUS_GATEWAY},{target}"));
        providers.push(ProviderSpec::inline(CAMPUS_GATEWAY, payload));
    }
    if tongji {
        // 同济实测的共享地址子网，须先于 LAN 的 100.64.0.0/10。
        push_unique(
            rules,
            format!("IP-CIDR,100.64.128.0/17,{target},no-resolve"),
        );
    }
}

fn push_campus(rules: &mut Vec<String>, config: &AppConfig, ctx: &RuleContext) {
    let target = if ctx.vpn_configured {
        names::GROUP_CAMPUS
    } else {
        names::DIRECT
    };
    if config.campus_vpn.school() == School::Tongji {
        push_unique(rules, format!("DOMAIN-SUFFIX,{TONGJI_DOMAIN},{target}"));
        push_unique(rules, format!("IP-CIDR,10.0.0.0/8,{target}"));
    } else {
        push_unique(rules, format!("RULE-SET,{FDU_IP},{target}"));
        push_unique(rules, format!("RULE-SET,{FDU_DOMAIN},{target}"));
    }

    // 额外校内域名：路由配置 + VPN 配置里的强制 RVPN 域名
    let mut domains: Vec<String> = config
        .routing
        .extra_campus_domains
        .iter()
        .chain(config.campus_vpn.custom_proxy_domains.iter())
        .filter(|domain| util::is_domain(domain))
        .map(|domain| util::normalize_domain(domain))
        .collect();
    domains.sort();
    domains.dedup();
    for domain in domains {
        let domain = domain.trim_start_matches("*.").trim_start_matches('.');
        if domain.is_empty() {
            continue;
        }
        push_unique(rules, format!("DOMAIN-SUFFIX,{domain},{target}"));
    }
}

fn push_ssh(rules: &mut Vec<String>, config: &AppConfig, ctx: &RuleContext) {
    if !ctx.ssh_configured {
        return;
    }
    for route in &config.ssh_proxy.routes {
        let value = route.value.trim();
        if value.is_empty() {
            continue;
        }
        if util::parse_ip(value).is_some() {
            push_unique(
                rules,
                format!("IP-CIDR,{value}/32,{},no-resolve", names::GROUP_SSH),
            );
        } else if util::parse_cidr_v4(value).is_some() {
            push_unique(
                rules,
                format!("IP-CIDR,{value},{},no-resolve", names::GROUP_SSH),
            );
        } else if util::parse_cidr_v6(value).is_some() {
            push_unique(
                rules,
                format!("IP-CIDR6,{value},{},no-resolve", names::GROUP_SSH),
            );
        } else if util::is_domain(value) {
            push_unique(
                rules,
                format!(
                    "DOMAIN-SUFFIX,{},{}",
                    util::normalize_domain(value),
                    names::GROUP_SSH
                ),
            );
        }
    }
}

fn push_custom(
    rules: &mut Vec<String>,
    warnings: &mut Vec<String>,
    config: &AppConfig,
    known_targets: &[String],
    high_priority: bool,
) {
    if config.routing.custom_rules_high_priority != high_priority {
        return;
    }
    let lines = custom::split_lines(&config.routing.custom_rules.join("\n"));
    let (normalized, custom_warnings) = custom::normalize_rules(&lines, known_targets);
    warnings.extend(custom_warnings);
    for rule in normalized {
        push_unique(rules, rule);
    }
}

fn push_foreign(rules: &mut Vec<String>, config: &AppConfig) {
    // 内置种子放在远程集合之前，规则集尚未下载时也能命中。
    push_unique(
        rules,
        format!("RULE-SET,{PROXY_SERVICES},{}", names::GROUP_PROXY),
    );
    if !config.routing.geo_rules {
        return;
    }
    for name in [META_ANTHROPIC, META_OPENAI, META_AI] {
        push_unique(rules, format!("RULE-SET,{name},{}", names::GROUP_PROXY));
    }
}

fn push_china(rules: &mut Vec<String>, config: &AppConfig, warnings: &mut Vec<String>) {
    // 显式国内规则：尽量在「漏网之鱼」之前命中，避免国内流量误落兜底组。
    // 国外服务规则已经写在前面，避免国内 CDN 或 GEOIP 把它们改判直连。
    push_unique(rules, format!("DOMAIN-SUFFIX,cn,{}", names::DIRECT));
    push_unique(
        rules,
        format!("RULE-SET,{CHINA_DOMAIN_FALLBACK},{}", names::DIRECT),
    );
    if config.routing.enhanced_rules {
        push_unique(
            rules,
            format!("RULE-SET,ChinaDomainRemote,{}", names::DIRECT),
        );
    }
    if config.routing.geo_rules {
        push_unique(rules, format!("RULE-SET,{META_CN},{}", names::DIRECT));
        push_unique(
            rules,
            format!("RULE-SET,{META_NOT_CN},{}", names::GROUP_PROXY),
        );
        push_unique(
            rules,
            format!("RULE-SET,{META_CN_IP},{},no-resolve", names::DIRECT),
        );
    } else {
        warnings.push("已关闭全面分流：国内 IP 直连能力受限，仅使用内置域名兜底".to_string());
    }
}

const NO_SUBSCRIPTION: &str = "未配置订阅：国外流量将没有可用出口";

fn collect_warnings(config: &AppConfig, ctx: &RuleContext, warnings: &mut Vec<String>) {
    if !ctx.subscription_available {
        warnings.push(NO_SUBSCRIPTION.to_string());
    }
    if !config.campus_vpn.enabled {
        warnings.push("校内 VPN 未启用：10.0.0.0/8 将直连".to_string());
    }
    if config.ssh_proxy.enabled && !ctx.ssh_configured {
        warnings.push("SSH 代理已启用但没有绑定任何域名/IP，暂不生效".to_string());
    }
    if ctx.on_campus && config.campus_vpn.skip_when_on_campus {
        warnings.push("检测到校园网：已跳过 VPN，校内流量直连".to_string());
    }
    if !config.campus_vpn.auto_detect_campus {
        warnings.push("校园网自动检测已关闭".to_string());
    }
}

fn push_unique(rules: &mut Vec<String>, rule: String) {
    if !rules.contains(&rule) {
        rules.push(rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campus::CampusRoutes;
    use crate::config::{defaults, AppConfig, CampusVpnProtocol};

    /// 每个目标的出口，按离线规则推算。
    fn exits<'a>(plan: &RulePlan, hosts: &[&'a str]) -> Vec<(&'a str, String)> {
        let payloads = providers::builtin_payloads().unwrap();
        hosts
            .iter()
            .map(|host| (*host, matcher::match_target(host, plan, &payloads).outbound))
            .collect()
    }

    /// 全局代理只放行防环和局域网，校内、国内和手写规则都不再分流。
    #[test]
    fn global_preset_sends_everything_but_the_lan_to_the_proxy() {
        let mut config = base_config();
        config.routing.preset = RoutingPreset::Global;
        config.routing.custom_rules = vec!["DOMAIN,git.example.com,DIRECT".into()];
        let plan = build(&config, &context());
        for (host, exit) in exits(
            &plan,
            &[
                "www.baidu.com",
                "www.fudan.edu.cn",
                "10.1.2.3",
                "example.net",
                "git.example.com",
                "www.example.org",
            ],
        ) {
            assert_eq!(exit, names::GROUP_PROXY, "{host}");
        }
        for (host, exit) in exits(&plan, &["192.168.1.1", "127.0.0.1", defaults::VPN_SERVER]) {
            assert_eq!(exit, names::DIRECT, "{host}");
        }
        // 用不到的规则集不必下载，否则首次连接要等它们。
        let providers: Vec<_> = plan.providers.iter().map(|spec| &spec.name).collect();
        assert_eq!(providers, [LAN]);
    }

    #[test]
    fn direct_preset_never_leaves_the_local_network() {
        let mut config = base_config();
        config.routing.preset = RoutingPreset::Direct;
        let plan = build(&config, &context());
        for (host, exit) in exits(&plan, &["www.fudan.edu.cn", "claude.ai", "www.example.org"]) {
            assert_eq!(exit, names::DIRECT, "{host}");
        }
    }

    fn base_config() -> AppConfig {
        let mut config = AppConfig::default();
        config.campus_vpn.username = "21300000000".into();
        config.subscription.enabled = true;
        config.subscription.url = "https://example.com/sub".into();
        config.ssh_proxy.enabled = true;
        config.ssh_proxy.host = "1.2.3.4".into();
        config.ssh_proxy.username = "root".into();
        config.ssh_proxy.routes.push(crate::config::SshRoute {
            value: "example.net".into(),
        });
        config
    }

    fn context() -> RuleContext {
        RuleContext {
            on_campus: false,
            vpn_configured: true,
            vpn_running: true,
            tongji_running: true,
            vpn_server_host: defaults::VPN_SERVER.into(),
            vpn_server_ips: vec!["202.120.224.58".into()],
            vpn_process_name: "fdu-connect".into(),
            core_process_name: "mihomo".into(),
            ssh_configured: true,
            local_subnets: vec!["192.168.1.0/24".into()],
            subscription_available: true,
            campus_routes: CampusRoutes::default(),
        }
    }

    fn position(plan: &RulePlan, needle: &str) -> usize {
        plan.rules
            .iter()
            .position(|rule| rule.starts_with(needle))
            .unwrap_or_else(|| panic!("缺少规则 {needle}: {:#?}", plan.rules))
    }

    fn gateway_routes() -> CampusRoutes {
        CampusRoutes {
            domains: vec!["lib.example.org".into()],
            cidrs: vec!["192.168.30.0/24".into(), "202.120.188.9/32".into()],
        }
    }

    #[test]
    fn tongji_uses_its_own_campus_rules_instead_of_fudan_sets() {
        // 登录要用到的地址始终直连，重连时不会绕回尚未建立的隧道。
        for (protocol, direct) in [
            (CampusVpnProtocol::MotionPro, vec!["vpn.tongji.cn"]),
            (
                CampusVpnProtocol::ATrust,
                vec!["vpn2.tongji.edu.cn", "iam.tongji.edu.cn"],
            ),
        ] {
            let mut config = base_config();
            config.campus_vpn.protocol = protocol;
            config.campus_vpn.server = direct[0].into();
            config.campus_vpn.custom_proxy_domains = vec!["lab.example.net".into()];
            let mut ctx = context();
            ctx.vpn_server_host = direct[0].into();
            let plan = build(&config, &ctx);
            for name in [FDU_IP, FDU_DOMAIN] {
                assert!(!plan.rules.iter().any(|rule| rule.contains(name)));
                assert!(!plan.providers.iter().any(|provider| provider.name == name));
            }
            let campus = names::GROUP_CAMPUS;
            for rule in [
                format!("DOMAIN-SUFFIX,tongji.edu.cn,{campus}"),
                format!("IP-CIDR,10.0.0.0/8,{campus}"),
                format!("DOMAIN-SUFFIX,lab.example.net,{campus}"),
            ] {
                // 必须早于国内直连规则，否则 .cn 会先被判为直连。
                assert!(position(&plan, &rule) < position(&plan, "DOMAIN-SUFFIX,cn,"));
            }
            for host in direct {
                assert!(
                    position(&plan, &format!("DOMAIN,{host},DIRECT"))
                        < position(&plan, "DOMAIN-SUFFIX,tongji.edu.cn,")
                );
            }
        }
    }

    #[test]
    fn gateway_routes_beat_private_ranges_but_not_the_local_network() {
        for (protocol, server) in [
            (CampusVpnProtocol::MotionPro, "vpn.tongji.cn"),
            (CampusVpnProtocol::ATrust, "atrust.example.edu"),
        ] {
            let mut config = base_config();
            config.campus_vpn.protocol = protocol;
            config.campus_vpn.server = server.into();
            let mut ctx = context();
            ctx.vpn_server_host = server.into();
            ctx.campus_routes = gateway_routes();
            let plan = build(&config, &ctx);
            let gateway = position(
                &plan,
                &format!("RULE-SET,{CAMPUS_GATEWAY},{}", names::GROUP_CAMPUS),
            );
            assert!(position(&plan, &format!("DOMAIN,{server},DIRECT")) < gateway);
            assert!(position(&plan, "IP-CIDR,192.168.1.0/24,DIRECT") < gateway);
            assert!(gateway < position(&plan, "RULE-SET,LAN,DIRECT"));
            let subnet_rules = plan
                .rules
                .iter()
                .filter(|rule| rule.starts_with("IP-CIDR,192.168.1.0/24"))
                .count();
            assert_eq!(subnet_rules, 1);
            let provider = plan
                .providers
                .iter()
                .find(|provider| provider.name == CAMPUS_GATEWAY)
                .and_then(ProviderSpec::inline_payload)
                .expect("gateway provider");
            assert_eq!(provider.rules, gateway_routes().matchers());
        }
    }

    #[test]
    fn high_priority_custom_rules_still_win_over_gateway_routes() {
        let mut config = base_config();
        config.campus_vpn.server = "vpn2.tongji.edu.cn".into();
        config.routing.custom_rules_high_priority = true;
        config.routing.custom_rules = vec!["DOMAIN,lib.example.org,DIRECT".into()];
        let mut ctx = context();
        ctx.campus_routes = gateway_routes();
        let plan = build(&config, &ctx);
        assert!(
            position(&plan, "DOMAIN,lib.example.org,DIRECT")
                < position(&plan, &format!("RULE-SET,{CAMPUS_GATEWAY}"))
        );
    }

    #[test]
    fn fudan_and_disabled_vpn_ignore_gateway_routes() {
        let mut ctx = context();
        let expected = build(&base_config(), &ctx);
        ctx.campus_routes = gateway_routes();
        assert_eq!(build(&base_config(), &ctx), expected);

        let mut config = base_config();
        config.campus_vpn.server = "vpn2.tongji.edu.cn".into();
        config.campus_vpn.enabled = false;
        ctx.vpn_configured = false;
        let plan = build(&config, &ctx);
        assert!(!plan.rules.iter().any(|rule| rule.contains(CAMPUS_GATEWAY)));
        assert!(plan
            .rules
            .contains(&"DOMAIN-SUFFIX,tongji.edu.cn,DIRECT".to_string()));
    }

    #[test]
    fn warns_when_the_gateway_grants_nothing() {
        let mut config = base_config();
        config.campus_vpn.server = "vpn2.tongji.edu.cn".into();
        let mut ctx = context();
        let warned = |plan: &RulePlan| plan.warnings.iter().any(|line| line.contains("没有下发"));
        assert!(warned(&build(&config, &ctx)));
        ctx.campus_routes = gateway_routes();
        assert!(!warned(&build(&config, &ctx)));
        // 尚未登录时谈不上「没有下发」。
        ctx.campus_routes = CampusRoutes::default();
        ctx.vpn_running = false;
        assert!(!warned(&build(&config, &ctx)));
        ctx.vpn_running = true;
        assert!(!warned(&build(&base_config(), &ctx)));
    }

    #[test]
    fn smart_plan_contains_required_rules_in_order() {
        let plan = build(&base_config(), &context());
        let rules = &plan.rules;
        let pos = |needle: &str| {
            rules
                .iter()
                .position(|rule| rule.contains(needle))
                .unwrap_or_else(|| panic!("缺少规则 {needle}: {rules:#?}"))
        };
        // VPN 服务器直连必须在最前
        assert!(pos(defaults::VPN_SERVER) < pos("RULE-SET,FDUIP"));
        // 10/8 在校内规则中
        assert!(pos("RULE-SET,FDUIP") < pos("RULE-SET,FDUDomain"));
        // 校内规则先于必须走代理的服务，服务规则先于国内直连
        assert!(pos("RULE-SET,FDUDomain") < pos("RULE-SET,ProxyServices"));
        assert!(pos("RULE-SET,ProxyServices") < pos("DOMAIN-SUFFIX,cn"));
        assert!(pos("RULE-SET,MetaCn,") < pos("RULE-SET,MetaNotCn"));
        assert!(pos("RULE-SET,MetaNotCn") < pos("RULE-SET,MetaCnIp"));
        assert!(pos("RULE-SET,MetaCnIp") < pos("MATCH,"));
        assert_eq!(
            rules.last().expect("last rule"),
            &format!("MATCH,{}", names::GROUP_FINAL)
        );
    }

    #[test]
    fn domestic_rules_and_unmatched_proxy_default() {
        let plan = build(&base_config(), &context());
        let rules = &plan.rules;
        let pos = |needle: &str| {
            rules
                .iter()
                .position(|rule| rule.contains(needle))
                .unwrap_or_else(|| panic!("缺少规则 {needle}: {rules:#?}"))
        };
        assert!(pos("RULE-SET,ProxyServices,🚀 代理") < pos("DOMAIN-SUFFIX,cn,DIRECT"));
        assert!(pos("RULE-SET,MetaAnthropic,🚀 代理") < pos("RULE-SET,MetaCn,"));
        assert!(pos("DOMAIN-SUFFIX,cn,DIRECT") < pos("RULE-SET,MetaCn,"));
        assert!(pos("RULE-SET,ChinaDomainFallback,DIRECT") < pos("RULE-SET,MetaNotCn"));
        assert!(pos("RULE-SET,MetaNotCn,🚀 代理") < pos("RULE-SET,MetaCnIp"));
        assert!(!rules.iter().any(|rule| rule.starts_with("GEOSITE,")));
        assert!(!rules.iter().any(|rule| rule.starts_with("GEOIP,")));
        // 有订阅时，未收录流量默认走代理，避免国外服务直连
        let final_group = plan
            .groups
            .iter()
            .find(|group| group.name == names::GROUP_FINAL)
            .expect("final group");
        assert_eq!(
            final_group.members.first().map(String::as_str),
            Some(names::GROUP_PROXY)
        );
        assert!(final_group.members.contains(&names::DIRECT.to_string()));
    }

    #[test]
    fn groups_have_expected_topology() {
        let plan = build(&base_config(), &context());
        let group = |name: &str| {
            plan.groups
                .iter()
                .find(|group| group.name == name)
                .unwrap_or_else(|| panic!("缺少组 {name}"))
        };
        assert!(group(names::GROUP_PROXY)
            .providers
            .contains(&"sub".to_string()));
        assert!(group(names::GROUP_AUTO).kind == GroupKind::UrlTest);
        assert!(group(names::GROUP_CAMPUS)
            .members
            .contains(&names::PROXY_FDU.to_string()));
        assert!(group(names::GROUP_SSH)
            .members
            .iter()
            .any(|member| member.starts_with("🖥 SSH-")));
        if adblock_enabled(&base_config()) {
            assert!(group(names::GROUP_ADBLOCK)
                .members
                .contains(&names::REJECT.to_string()));
        }
    }

    #[test]
    fn node_selection_manual_and_custom_auto() {
        let group = |plan: &RulePlan, name: &str| {
            plan.groups
                .iter()
                .find(|group| group.name == name)
                .unwrap_or_else(|| panic!("缺少组 {name}"))
                .clone()
        };

        // 手动模式：代理组为 select，不再默认指向自动测速组
        let mut config = base_config();
        config.node_selection.mode = crate::config::NodeSelectionMode::Manual;
        config.node_selection.selected = Some("香港 01".into());
        let plan = build(&config, &context());
        let proxy = group(&plan, names::GROUP_PROXY);
        assert_eq!(proxy.kind, GroupKind::Select);
        assert!(!proxy.members.contains(&names::GROUP_AUTO.to_string()));
        assert!(proxy.providers.contains(&"sub".to_string()));

        // 自动模式：自定义测速 URL / 间隔 / 容差进入 url-test 组
        let mut config = base_config();
        config.node_selection.mode = crate::config::NodeSelectionMode::Auto;
        config.node_selection.test_url = "https://cp.example.com/204".into();
        config.node_selection.interval_seconds = 120;
        config.node_selection.tolerance_ms = 80;
        let plan = build(&config, &context());
        let auto = group(&plan, names::GROUP_AUTO);
        assert_eq!(auto.kind, GroupKind::UrlTest);
        assert_eq!(auto.url.as_deref(), Some("https://cp.example.com/204"));
        assert_eq!(auto.interval, 120);
        assert_eq!(auto.tolerance, 80);
        assert!(group(&plan, names::GROUP_PROXY)
            .members
            .contains(&names::GROUP_AUTO.to_string()));
    }

    #[test]
    fn on_campus_switches_default_campus_target() {
        let mut ctx = context();
        ctx.on_campus = true;
        let plan = build(&base_config(), &ctx);
        let campus = plan
            .groups
            .iter()
            .find(|group| group.name == names::GROUP_CAMPUS)
            .expect("campus group");
        assert_eq!(campus.members.first().expect("first member"), names::DIRECT);
    }

    #[test]
    fn ssh_routes_become_rules() {
        let plan = build(&base_config(), &context());
        assert!(plan
            .rules
            .iter()
            .any(|rule| rule == &format!("DOMAIN-SUFFIX,example.net,{}", names::GROUP_SSH)));
    }

    #[test]
    fn multiple_provider_ips_and_processes_are_deduped() {
        let mut ctx = context();
        ctx.vpn_server_ips = vec!["202.120.224.58".into(), "202.120.224.58".into()];
        let plan = build(&base_config(), &ctx);
        let count = plan
            .rules
            .iter()
            .filter(|rule| rule.contains("202.120.224.58/32"))
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn minimal_preset_has_no_china_rules() {
        let mut config = base_config();
        config.routing.preset = RoutingPreset::Minimal;
        let plan = build(&config, &context());
        assert!(!plan.rules.iter().any(|rule| rule.starts_with("GEOIP,CN")));
        assert!(!plan
            .rules
            .iter()
            .any(|rule| rule.contains("ChinaDomainFallback") || rule.contains("ProxyServices")));
        let expected = format!("MATCH,{}", names::GROUP_FINAL);
        assert_eq!(
            plan.rules.last().map(String::as_str),
            Some(expected.as_str())
        );
        let final_group = plan
            .groups
            .iter()
            .find(|group| group.name == names::GROUP_FINAL)
            .expect("final");
        assert_eq!(
            final_group.members.first().map(String::as_str),
            Some(names::GROUP_PROXY)
        );
    }

    #[test]
    fn custom_rules_are_inserted_and_validated() {
        let mut config = base_config();
        config.routing.custom_rules =
            vec!["DOMAIN,git.example.com,🚀 代理".into(), "BAD,RULE".into()];
        let plan = build(&config, &context());
        assert!(plan
            .rules
            .iter()
            .any(|rule| rule == "DOMAIN,git.example.com,🚀 代理"));
        assert!(!plan.warnings.is_empty());
    }

    #[test]
    fn disabled_vpn_makes_campus_direct() {
        let mut config = base_config();
        config.campus_vpn.enabled = false;
        let mut ctx = context();
        ctx.vpn_configured = false;
        let plan = build(&config, &ctx);
        assert!(plan
            .rules
            .iter()
            .any(|rule| rule == &format!("RULE-SET,{FDU_IP},{}", names::DIRECT)));
    }
}
