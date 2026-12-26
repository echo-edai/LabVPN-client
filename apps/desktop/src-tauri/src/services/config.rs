//! 配置持久化与信封组装。

use std::collections::BTreeMap;

use labvpn_core::config::{defaults, AppConfig, CampusVpnConfig, CampusVpnProtocol};

use crate::dto::{ConfigEnvelope, SecretUpdates};
use crate::error::{CmdResult, CommandError};
use crate::paths::AppPaths;
use crate::services::secrets::SecretStore;

/// 读取配置；损坏时备份并回退默认配置。
pub fn load(paths: &AppPaths) -> (AppConfig, Vec<String>) {
    let mut warnings = Vec::new();
    if !paths.config_file.exists() {
        return (AppConfig::default(), warnings);
    }
    let raw = match std::fs::read_to_string(&paths.config_file) {
        Ok(raw) => raw,
        Err(err) => {
            warnings.push(format!("读取配置失败：{err}"));
            return (AppConfig::default(), warnings);
        }
    };
    if raw.trim().is_empty() {
        return (AppConfig::default(), warnings);
    }
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(value) => match AppConfig::migrate_json(value) {
            Ok(config) => (config, warnings),
            Err(err) => {
                warnings.push(format!("配置迁移失败：{err}"));
                backup_corrupt(paths);
                (AppConfig::default(), warnings)
            }
        },
        Err(err) => {
            warnings.push(format!("配置 JSON 解析失败：{err}"));
            backup_corrupt(paths);
            (AppConfig::default(), warnings)
        }
    }
}

fn backup_corrupt(paths: &AppPaths) {
    let backup = paths.config_file.with_extension("json.bak");
    let _ = std::fs::rename(&paths.config_file, &backup);
    log::warn!("已将损坏配置备份到 {}", backup.display());
}

/// 原子写入配置（0600）。
pub fn save(paths: &AppPaths, config: &AppConfig) -> CmdResult<()> {
    let serialized = serde_json::to_string_pretty(config)?;
    let tmp = paths.config_file.with_extension("json.tmp");
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(serialized.as_bytes())?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &paths.config_file)?;
    Ok(())
}

/// 解析导入的配置 JSON。
pub fn parse_import(json: &str) -> CmdResult<AppConfig> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|err| CommandError::new("config", format!("配置 JSON 解析失败: {err}")))?;
    Ok(AppConfig::migrate_json(value)?)
}

/// 组装配置信封（含密钥存在状态与校验结果）。
pub fn envelope(paths: &AppPaths, config: &AppConfig, secrets: &SecretStore) -> ConfigEnvelope {
    let mut secrets_present = BTreeMap::new();
    for key in referenced_secret_keys(config) {
        secrets_present.insert(key.clone(), secrets.contains(&key));
    }
    ConfigEnvelope {
        fudan_defaults: CampusVpnConfig::default(),
        config: config.clone(),
        secrets_present,
        validation: config.validate(),
        paths: paths.info(),
    }
}

/// 配置中引用到的全部密钥键。
pub fn referenced_secret_keys(config: &AppConfig) -> Vec<String> {
    let tongji = CampusVpnConfig {
        protocol: CampusVpnProtocol::MotionPro,
        server: defaults::TONGJI_VPN_SERVER.to_string(),
        ..Default::default()
    };
    let mut keys = vec![
        config.engine.controller_secret_ref.clone(),
        crate::services::vpn::session_key(&config.campus_vpn),
        config.campus_vpn.password_key(),
        tongji.password_key(),
    ];
    if let Some(key) = &config.campus_vpn.password_ref {
        keys.push(key.clone());
    }
    if let Some(key) = &config.campus_vpn.totp_secret_ref {
        keys.push(key.clone());
    }
    if let Some(key) = &config.ssh_proxy.password_ref {
        keys.push(key.clone());
    }
    if let Some(key) = &config.ssh_proxy.private_key_passphrase_ref {
        keys.push(key.clone());
    }
    keys.sort();
    keys.dedup();
    keys
}

/// 应用密钥更新。
pub fn apply_secret_updates(secrets: &SecretStore, updates: SecretUpdates) -> CmdResult<()> {
    if updates.is_empty() {
        return Ok(());
    }
    secrets.set_many(updates)
}

/// 确保控制端口 secret 存在（不存在则生成并保存）。
pub fn ensure_controller_secret(secrets: &SecretStore, config: &AppConfig) -> CmdResult<String> {
    let key = config.engine.controller_secret_ref.trim();
    if key.is_empty() {
        return Err(CommandError::new("config", "控制端口密钥引用为空"));
    }
    secrets.get_or_create(key, 24)
}

/// 供测试/诊断使用：把配置序列化为 JSON（脱敏订阅 URL 中的敏感查询参数）。
pub fn export_json(config: &AppConfig) -> CmdResult<String> {
    let mut sanitized = config.clone();
    sanitized.subscription.url = crate::util::redact_url(&sanitized.subscription.url);
    for profile in &mut sanitized.subscription.profiles {
        profile.url = crate::util::redact_url(&profile.url);
    }
    Ok(serde_json::to_string_pretty(&sanitized)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn referenced_secret_keys_includes_atrust_session_key() {
        let config = AppConfig::default();
        let expected = crate::services::vpn::session_key(&config.campus_vpn);
        let keys = referenced_secret_keys(&config);
        assert!(keys.contains(&expected));
    }

    #[test]
    fn referenced_secret_keys_cover_the_password_of_each_protocol() {
        use labvpn_core::config::secret_keys;
        let mut config = AppConfig::default();
        // 还没切换学校时，界面也要知道同济的密码是否已保存。
        let expected = [
            "campus_vpn.motionpro:vpn.tongji.cn",
            secret_keys::CAMPUS_PASSWORD,
        ];
        let keys = referenced_secret_keys(&config);
        for key in expected {
            assert!(keys.iter().any(|item| item == key), "{key}");
        }
        config.campus_vpn.protocol = CampusVpnProtocol::MotionPro;
        config.campus_vpn.server = "vpn.example.edu".into();
        let keys = referenced_secret_keys(&config);
        for key in expected
            .into_iter()
            .chain(["campus_vpn.motionpro:vpn.example.edu"])
        {
            assert!(keys.iter().any(|item| item == key), "{key}");
        }
    }

    #[test]
    fn export_json_redacts_subscription_url_query_secrets() {
        let mut config = AppConfig::default();
        config.subscription.url =
            "https://sub.example.com/api/v1/client/subscribe?token=super-secret-123&flag=1".into();
        let exported = export_json(&config).expect("export config");
        assert!(!exported.contains("super-secret-123"));
        assert!(exported.contains("https://sub.example.com/api/v1/client/subscribe"));
    }
}
