//! 核对下发的档案与 mihomo 实际运行的规则，不请求外网。

use std::collections::BTreeMap;
use std::sync::Arc;

use labvpn_core::rules::import::{Outlet, Profile};
use labvpn_core::rules::providers::ProviderSource;
use labvpn_core::{rules::RulePlan, util::sha256_hex};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportState {
    None,
    Offline,
    Pending,
    Verified,
    Partial,
    InactiveMode,
    Mismatch,
    Unavailable,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    pub state: ImportState,
    pub conditions: usize,
    pub providers: usize,
    pub fallback: Option<Outlet>,
    pub hits: u64,
}

impl ImportStatus {
    pub fn new(state: ImportState) -> Self {
        Self {
            state,
            conditions: 0,
            providers: 0,
            fallback: None,
            hits: 0,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct LiveRule {
    #[serde(rename = "type")]
    kind: String,
    payload: String,
    proxy: String,
    #[serde(default)]
    extra: RuleExtra,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleExtra {
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    hit_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LiveProvider {
    vehicle_type: String,
    behavior: String,
    rule_count: usize,
    #[serde(default)]
    payload: Option<Vec<String>>,
}

struct ExpectedRule {
    kind: String,
    payload: String,
    proxy: String,
}

impl ExpectedRule {
    fn parse(line: &str) -> Self {
        let mut fields = line.split(',');
        let kind = kind_key(fields.next().unwrap_or_default());
        let mut payload = fields.next().unwrap_or_default().to_owned();
        let proxy = if kind == "match" {
            std::mem::take(&mut payload)
        } else {
            fields.next().unwrap_or_default().to_owned()
        };
        Self {
            kind,
            payload,
            proxy,
        }
    }

    fn matches(&self, live: &LiveRule) -> bool {
        !live.extra.disabled
            && self.kind == kind_key(&live.kind)
            && self.payload.eq_ignore_ascii_case(&live.payload)
            && self.proxy == live.proxy
    }
}

fn kind_key(kind: &str) -> String {
    kind.replace('-', "").to_ascii_lowercase()
}

fn digest(payload: &[String]) -> String {
    // 匹配条件已校验不含换行，可直接用换行作为边界。
    sha256_hex(payload.join("\n"))
}

/// 每次启动保存实际下发的档案和预期规则，不从界面或磁盘倒推运行态。
pub(super) struct ExpectedImport {
    profile: Arc<Profile>,
    first: usize,
    rule_count: usize,
    rules: Vec<ExpectedRule>,
    sets: BTreeMap<String, (usize, String)>,
    fallback_rule: Option<ExpectedRule>,
    fallback: Option<Outlet>,
    conditions: usize,
    complete: bool,
    /// 当前预设是否使用导入的规则
    active: bool,
}

impl ExpectedImport {
    pub fn new(profile: Arc<Profile>, plan: &RulePlan) -> Option<Self> {
        let Some(layout) = plan.imported.as_ref() else {
            // 全局代理和全部直连没有导入规则的位置；损坏的档案同样没有，但不能算作已生效。
            return profile.valid().then(|| Self {
                profile,
                first: 0,
                rule_count: 0,
                rules: Vec::new(),
                sets: BTreeMap::new(),
                fallback_rule: None,
                fallback: None,
                conditions: 0,
                complete: false,
                active: false,
            });
        };
        let rules: Vec<_> = plan
            .rules
            .get(layout.rules.clone())?
            .iter()
            .map(|line| ExpectedRule::parse(line))
            .collect();
        // 校内网关等内联规则集不属于档案，只核验档案引用的部分。
        let sets = plan
            .providers
            .iter()
            .filter(|provider| {
                rules
                    .iter()
                    .any(|rule| rule.kind == "ruleset" && rule.payload == provider.name)
            })
            .filter_map(|provider| {
                if let ProviderSource::Inline { payload } = &provider.source {
                    Some((provider.name.clone(), (payload.len(), digest(payload))))
                } else {
                    None
                }
            })
            .collect();
        let complete = profile
            .entries
            .iter()
            .map(|entry| entry.matchers.len())
            .sum::<usize>()
            == layout.condition_count
            && profile.fallback == layout.fallback;
        Some(Self {
            profile,
            first: layout.rules.start,
            rule_count: plan.rules.len(),
            rules,
            sets,
            fallback_rule: layout
                .fallback
                .and_then(|_| plan.rules.last())
                .map(|rule| ExpectedRule::parse(rule)),
            fallback: layout.fallback,
            conditions: layout.condition_count,
            complete,
            active: true,
        })
    }

    pub fn same_profile(&self, saved: &Arc<Profile>) -> bool {
        Arc::ptr_eq(&self.profile, saved) || self.profile == *saved
    }

    pub fn verify(
        &self,
        mode: &str,
        live: &[LiveRule],
        providers: &BTreeMap<String, LiveProvider>,
    ) -> ImportStatus {
        if mode != "rule" || !self.active {
            return ImportStatus::new(ImportState::InactiveMode);
        }
        let Some(entries) = live.get(self.first..self.first + self.rules.len()) else {
            return ImportStatus::new(ImportState::Mismatch);
        };
        if live.len() != self.rule_count
            || !self
                .rules
                .iter()
                .zip(entries)
                .all(|(expected, actual)| expected.matches(actual))
            || self
                .fallback_rule
                .as_ref()
                .is_some_and(|expected| !live.last().is_some_and(|actual| expected.matches(actual)))
        {
            return ImportStatus::new(ImportState::Mismatch);
        }
        for (name, (count, fingerprint)) in &self.sets {
            let Some(provider) = providers.get(name) else {
                return ImportStatus::new(ImportState::Mismatch);
            };
            if provider.vehicle_type != "Inline"
                || provider.behavior != "Classical"
                || provider.rule_count != *count
            {
                return ImportStatus::new(ImportState::Mismatch);
            }
            let Some(payload) = provider.payload.as_ref() else {
                return ImportStatus::new(ImportState::Unavailable);
            };
            if payload.len() != *count || digest(payload) != *fingerprint {
                return ImportStatus::new(ImportState::Mismatch);
            }
        }
        ImportStatus {
            state: if self.complete {
                ImportState::Verified
            } else {
                ImportState::Partial
            },
            conditions: self.conditions,
            providers: self.sets.len(),
            fallback: self.fallback,
            hits: entries
                .iter()
                .fold(0u64, |sum, rule| sum.saturating_add(rule.extra.hit_count)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use labvpn_core::config::{AppConfig, RoutingPreset};
    use labvpn_core::rules::{self, import::Entry, RuleContext};

    fn fixture() -> (
        Arc<Profile>,
        ExpectedImport,
        Vec<LiveRule>,
        BTreeMap<String, LiveProvider>,
    ) {
        let profile = Arc::new(Profile {
            name: "test.conf".into(),
            entries: vec![
                Entry {
                    outlet: Outlet::Reject,
                    matchers: vec![
                        "DOMAIN-SUFFIX,test.invalid".into(),
                        "DOMAIN,example.test".into(),
                    ],
                },
                Entry {
                    outlet: Outlet::Direct,
                    matchers: vec!["DOMAIN,test.example".into()],
                },
            ],
            fallback: Some(Outlet::Proxy),
        });
        let mut config = AppConfig::default();
        config.routing.imported_rules = Some(profile.clone());
        let plan = rules::build(&config, &RuleContext::default());
        let expected = ExpectedImport::new(profile.clone(), &plan).unwrap();
        let live = plan
            .rules
            .iter()
            .map(|line| {
                let entry = ExpectedRule::parse(line);
                LiveRule {
                    kind: entry.kind,
                    payload: entry.payload,
                    proxy: entry.proxy,
                    extra: RuleExtra::default(),
                }
            })
            .collect();
        let sets = plan
            .providers
            .iter()
            .filter_map(|spec| {
                if let ProviderSource::Inline { payload } = &spec.source {
                    Some((
                        spec.name.clone(),
                        LiveProvider {
                            rule_count: payload.len(),
                            vehicle_type: "Inline".into(),
                            behavior: "Classical".into(),
                            payload: Some(payload.clone()),
                        },
                    ))
                } else {
                    None
                }
            })
            .collect();
        (profile, expected, live, sets)
    }

    /// 全局代理和全部直连不使用导入的规则，应如实说明，而不是提示等待应用。
    #[test]
    fn presets_without_rules_leave_the_profile_inactive() {
        let (profile, _, live, sets) = fixture();
        for preset in [RoutingPreset::Global, RoutingPreset::Direct] {
            let mut config = AppConfig::default();
            config.routing.imported_rules = Some(profile.clone());
            config.routing.preset = preset;
            let plan = rules::build(&config, &RuleContext::default());
            let expected = ExpectedImport::new(profile.clone(), &plan).expect("应保留档案");
            assert!(expected.same_profile(&profile));
            assert_eq!(
                expected.verify("rule", &live, &sets).state,
                ImportState::InactiveMode
            );
        }
    }

    #[test]
    fn campus_gateway_rules_do_not_count_as_imported() {
        let (profile, ..) = fixture();
        let mut config = AppConfig::default();
        config.campus_vpn.server = "vpn2.tongji.edu.cn".into();
        config.routing.imported_rules = Some(profile.clone());
        let plan = rules::build(
            &config,
            &RuleContext {
                vpn_configured: true,
                vpn_running: true,
                campus_routes: labvpn_core::campus::CampusRoutes {
                    domains: vec!["lib.example.org".into()],
                    cidrs: Vec::new(),
                },
                ..Default::default()
            },
        );
        assert!(plan
            .providers
            .iter()
            .any(|provider| provider.name == labvpn_core::rules::providers::CAMPUS_GATEWAY));
        let expected = ExpectedImport::new(profile, &plan).unwrap();
        assert_eq!(expected.sets.keys().collect::<Vec<_>>(), ["LabVPNImport0"]);
    }

    #[test]
    fn reads_current_contents_and_hits_not_just_the_profile_name() {
        let (profile, expected, mut rules, mut sets) = fixture();
        rules[expected.first].extra.hit_count = 7;
        let status = expected.verify("rule", &rules, &sets);
        assert_eq!(status.state, ImportState::Verified);
        assert_eq!(
            (status.conditions, status.providers, status.hits),
            (3, 1, 7)
        );
        assert_eq!(status.fallback, Some(Outlet::Proxy));

        let mut changed = profile.as_ref().clone();
        changed.entries[0].matchers[0] = "DOMAIN-SUFFIX,changed.invalid".into();
        assert!(!expected.same_profile(&Arc::new(changed)));

        let provider = sets.values_mut().next().unwrap();
        provider.payload.as_mut().unwrap()[0] = "DOMAIN-SUFFIX,changed.invalid".into();
        assert_eq!(
            expected.verify("rule", &rules, &sets).state,
            ImportState::Mismatch
        );
        sets.values_mut().next().unwrap().payload = None;
        assert_eq!(
            expected.verify("rule", &rules, &sets).state,
            ImportState::Unavailable
        );
    }

    #[test]
    fn requires_rule_mode_correct_order_and_enabled_fallback() {
        let (_, expected, mut rules, sets) = fixture();
        assert_eq!(
            expected.verify("global", &rules, &sets).state,
            ImportState::InactiveMode
        );
        rules.swap(expected.first, expected.first + 1);
        assert_eq!(
            expected.verify("rule", &rules, &sets).state,
            ImportState::Mismatch
        );
        rules.swap(expected.first, expected.first + 1);
        rules.last_mut().unwrap().extra.disabled = true;
        assert_eq!(
            expected.verify("rule", &rules, &sets).state,
            ImportState::Mismatch
        );
    }

    #[test]
    fn missing_outlets_are_not_reported_as_fully_active() {
        let mut config = AppConfig::default();
        let profile = Arc::new(Profile {
            name: "ssh.conf".into(),
            entries: vec![Entry {
                outlet: Outlet::Ssh,
                matchers: vec!["DOMAIN,example.test".into()],
            }],
            fallback: None,
        });
        config.routing.imported_rules = Some(profile.clone());
        let plan = rules::build(&config, &RuleContext::default());
        let expected = ExpectedImport::new(profile, &plan).unwrap();
        let live: Vec<_> = plan
            .rules
            .iter()
            .map(|line| {
                let entry = ExpectedRule::parse(line);
                LiveRule {
                    kind: entry.kind,
                    payload: entry.payload,
                    proxy: entry.proxy,
                    extra: RuleExtra::default(),
                }
            })
            .collect();
        let status = expected.verify("rule", &live, &BTreeMap::new());
        assert_eq!(status.state, ImportState::Partial);
        assert_eq!(status.conditions, 0);
    }
}
