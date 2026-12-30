//! 配置相关命令。

use std::time::Duration;

use tauri::State;

use labvpn_core::config::{AppConfig, ValidationIssue};
use labvpn_core::rules::custom::{self, parse_rule};
use labvpn_core::rules::import::{Outlet, Preview};
use labvpn_core::rules::matcher;
use labvpn_core::rules::names;
use labvpn_core::rules::presets::PresetInfo;

use crate::dto::{
    ConfigEnvelope, DiagnosticsResult, LiveHit, PreviewResult, RuleValidation, SecretUpdates,
};
use crate::error::{CmdResult, CommandError};
use crate::services::rule_runtime::ImportStatus;
use crate::services::{config as config_service, live_route, orchestrator};
use crate::state::AppState;

/// 读取配置信封。
#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> ConfigEnvelope {
    state.config_envelope()
}

/// 保存配置（同时更新密钥）。
#[tauri::command]
pub async fn save_config(
    state: State<'_, AppState>,
    mut config: AppConfig,
    secrets: SecretUpdates,
) -> CmdResult<ConfigEnvelope> {
    let _profiles = state.subscription_operation.lock().await;
    if state.config_snapshot().subscription != config.subscription {
        state.nodes.wait_cancelled().await;
    }
    config.version = labvpn_core::config::CONFIG_VERSION;
    if !config.ui.setup_completed && config.has_configured_service() {
        config.ui.setup_completed = true;
    }
    state.save_config_with_secrets(config, secrets)?;
    Ok(state.config_envelope())
}

/// 重置为默认配置（不清除密钥库，便于重新填写）。
#[tauri::command]
pub async fn reset_config(state: State<'_, AppState>) -> CmdResult<ConfigEnvelope> {
    let _profiles = state.subscription_operation.lock().await;
    state.nodes.wait_cancelled().await;
    state.save_config(AppConfig::default())?;
    state.logs.warn("config", "配置已重置为默认值");
    Ok(state.config_envelope())
}

/// 导出配置 JSON（不含密钥明文）。
#[tauri::command]
pub fn export_config(state: State<'_, AppState>) -> CmdResult<String> {
    config_service::export_json(&state.config_snapshot())
}

/// 导入配置 JSON。
#[tauri::command]
pub async fn import_config(
    state: State<'_, AppState>,
    json: String,
    secrets: SecretUpdates,
) -> CmdResult<ConfigEnvelope> {
    let _profiles = state.subscription_operation.lock().await;
    state.nodes.wait_cancelled().await;
    let config = config_service::parse_import(&json)?;
    state.save_config_with_secrets(config, secrets)?;
    state.logs.info("config", "配置已导入");
    Ok(state.config_envelope())
}

/// 校验给定配置。
#[tauri::command]
pub fn validate_config(config: AppConfig) -> Vec<ValidationIssue> {
    config.validate()
}

/// 生成配置预览。
#[tauri::command]
pub async fn preview_config(state: State<'_, AppState>) -> CmdResult<PreviewResult> {
    orchestrator::preview(state.inner()).await
}

/// 获取分流预设。
#[tauri::command]
pub fn get_presets() -> Vec<PresetInfo> {
    labvpn_core::rules::presets::all()
}

/// 预览选中的文件或公开 lazy_group，无落盘操作。
#[tauri::command]
pub async fn preview_rule_import(
    file_name: Option<String>,
    text: Option<String>,
    default_outlet: Outlet,
    fetch_public: bool,
) -> CmdResult<Preview> {
    let local = match (file_name, text) {
        (Some(name), Some(text)) => Some((name, text)),
        (None, None) => None,
        _ => {
            return Err(CommandError::new(
                "rule_import_format",
                "缺少文件内容 / Missing rule file contents",
            ))
        }
    };
    crate::services::rule_import::preview_file(local, default_outlet, fetch_public).await
}

/// 核验已保存档案与运行中的核心，保证查询期间不会切换会话。
#[tauri::command]
pub async fn imported_rules_status(
    state: State<'_, AppState>,
) -> Result<ImportStatus, CommandError> {
    let _operation = state.connection_operation.lock().await;
    let saved = state.config_snapshot().routing.imported_rules;
    Ok(state.engine.imported_rules_status(saved).await)
}

/// 校验一组自定义规则。
#[tauri::command]
pub fn validate_rules(rules: Vec<String>) -> RuleValidation {
    let known: Vec<String> = names::all_groups()
        .into_iter()
        .chain([
            names::DIRECT.to_string(),
            names::REJECT.to_string(),
            names::PROXY_FDU.to_string(),
        ])
        .collect();
    let mut valid = Vec::new();
    let mut invalid = Vec::new();
    let mut warnings = Vec::new();
    for line in rules {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match parse_rule(trimmed) {
            Ok(parsed) => {
                if parsed.kind == "MATCH" {
                    invalid.push(trimmed.to_string());
                    warnings.push("自定义规则不允许 MATCH（系统自动补全）".to_string());
                    continue;
                }
                if known.iter().any(|target| target == &parsed.target)
                    || parsed.target == names::DIRECT
                    || parsed.target == names::REJECT
                {
                    valid.push(parsed.to_rule_string());
                } else {
                    invalid.push(trimmed.to_string());
                    warnings.push(format!("出口「{}」不存在", parsed.target));
                }
            }
            Err(err) => {
                invalid.push(trimmed.to_string());
                warnings.push(err);
            }
        }
    }
    let _ = custom::normalize_rules(&valid, &known);
    RuleValidation {
        valid,
        invalid,
        warnings,
    }
}

/// 测试连接最多等这么久；核心连接一个目标的上限是 5 秒。
const PROBE_LIMIT: Duration = Duration::from_secs(7);

/// 分流诊断：离线推算命中的规则与出口；已连接时再用一条测试连接取得实际结果。
#[tauri::command]
pub async fn diagnose_target(
    state: State<'_, AppState>,
    input: String,
) -> CmdResult<DiagnosticsResult> {
    let Some((host, port)) = live_route::parse_target(&input) else {
        return Err(CommandError::new(
            "diagnose",
            "请输入域名、IP 或网址 / Enter a domain, IP address or URL",
        ));
    };
    let live = async {
        let (api, mixed_port) = state.engine.forwarding().await?;
        let route = live_route::probe(&api, mixed_port, &host, port, PROBE_LIMIT).await;
        route.unwrap_or_else(|error| {
            log::warn!("分流诊断没有取得实际结果：{error}");
            None
        })
    };
    let (plan, live) = tokio::join!(orchestrator::rule_plan(state.inner()), live);
    let plan = plan?;
    let mut payloads = labvpn_core::rules::providers::builtin_payloads()?;
    payloads.extend(
        plan.providers
            .iter()
            .filter_map(|provider| provider.inline_payload()),
    );
    let outcome = matcher::match_target(&host, &plan, &payloads);
    Ok(DiagnosticsResult {
        input: outcome.input,
        matched: outcome.matched,
        rule: outcome.rule,
        outbound: outcome.outbound,
        notes: outcome.notes,
        live,
    })
}

/// 实时命中表：当前连接各自命中的规则与走向；未连接时为空。
#[tauri::command]
pub async fn live_hits(state: State<'_, AppState>) -> CmdResult<Vec<LiveHit>> {
    let Some((api, _)) = state.engine.forwarding().await else {
        return Ok(Vec::new());
    };
    Ok(live_route::hits(api.connections().await?))
}
