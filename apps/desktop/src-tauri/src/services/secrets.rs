//! 本机加密密钥库（AES-256-GCM + 机器绑定密钥）。
//!
//! 说明：这是 Keychain/Credential Manager/Secret Service 之外的**兜底方案**，
//! 三者不可用或实现成本高的场景下保证密码不落明文，文件权限 0600。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CmdResult, CommandError};

const KEY_CONTEXT: &str = "labvpn-secrets-v1";
/// 密钥库文件版本
const FILE_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct SecretFile {
    version: u32,
    nonce: String,
    data: String,
}

/// 加密密钥库。
pub struct SecretStore {
    path: PathBuf,
    key: [u8; 32],
    cache: Mutex<BTreeMap<String, String>>,
}

impl SecretStore {
    /// 加载（不存在时以空库启动；仅在确认文件损坏或硬件标识确定时备份，避免 I/O 或临时探测失败覆盖密钥库）。
    pub fn load(path: PathBuf) -> Self {
        let (key, cache) = load_store_state(&path);
        Self {
            path,
            key,
            cache: Mutex::new(cache),
        }
    }

    /// 读取密钥。
    pub fn get(&self, key: &str) -> Option<String> {
        self.cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(key).cloned())
    }

    /// 写入单条密钥并落盘。
    pub fn set(&self, key: &str, value: &str) -> CmdResult<()> {
        let mut updates = BTreeMap::new();
        updates.insert(key.to_string(), value.to_string());
        self.set_many(updates)
    }

    /// 批量写入（空值表示删除）。
    pub fn set_many(&self, updates: BTreeMap<String, String>) -> CmdResult<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| CommandError::new("secrets", "密钥库锁损坏"))?;
        for (key, value) in updates {
            if value.is_empty() {
                cache.remove(&key);
            } else {
                cache.insert(key, value);
            }
        }
        persist(&self.path, &self.key, &cache)
    }

    /// 某密钥是否存在。
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// 若不存在则生成随机值并保存（用于控制端口 secret）。
    pub fn get_or_create(&self, key: &str, length: usize) -> CmdResult<String> {
        if let Some(value) = self.get(key) {
            if !value.is_empty() {
                return Ok(value);
            }
        }
        let value = random_hex(length.max(16));
        self.set(key, &value)?;
        Ok(value)
    }
}

/// 生成密码学随机十六进制串。
pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    if getrandom::fill(&mut buffer).is_err() {
        // 极端情况下兜底（不理想但不会 panic）
        let uuid = uuid::Uuid::new_v4();
        return uuid.simple().to_string();
    }
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 生成随机 UUID v4 字符串（测试辅助）。
#[cfg(test)]
pub fn random_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Debug, PartialEq, Eq)]
enum ReadSecretError {
    Io(String),
    Corrupt(String),
    DecryptMismatch(String),
}

impl std::fmt::Display for ReadSecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(msg) | Self::Corrupt(msg) | Self::DecryptMismatch(msg) => f.write_str(msg),
        }
    }
}

fn load_store_state(path: &Path) -> ([u8; 32], BTreeMap<String, String>) {
    let fallback_path = fallback_id_path(path);
    if let Some(hw_id) = platform_machine_id() {
        let key = derive_key_from(&hw_id);
        match read_file(path, &key) {
            Ok(map) => return (key, map),
            Err(ReadSecretError::Io(message)) => {
                log::warn!("密钥库读取 I/O 失败（保留原文件不覆盖）: {message}");
                return (key, BTreeMap::new());
            }
            Err(ReadSecretError::DecryptMismatch(message)) => {
                if let Some((compat_key, map)) = try_compat_keys(path, &fallback_path) {
                    return (compat_key, map);
                }
                log::warn!("密钥库解密失败（{message}），已备份损坏文件并重新开始");
                backup_corrupted_file(path);
                return (key, BTreeMap::new());
            }
            Err(ReadSecretError::Corrupt(message)) => {
                log::warn!("密钥库格式损坏（{message}），已备份并重新开始");
                backup_corrupted_file(path);
                return (key, BTreeMap::new());
            }
        }
    }

    if let Some(fallback_id) = read_fallback_id(&fallback_path) {
        let key = derive_key_from(&fallback_id);
        match read_file(path, &key) {
            Ok(map) => return (key, map),
            Err(ReadSecretError::Io(message)) => {
                log::warn!("密钥库读取 I/O 失败（保留原文件不覆盖）: {message}");
                return (key, BTreeMap::new());
            }
            Err(ReadSecretError::DecryptMismatch(message)) => {
                if let Some((legacy_key, map)) = try_legacy_key(path) {
                    return (legacy_key, map);
                }
                log::warn!("硬件机器标识暂不可用且兜底密钥不匹配（{message}），保留原密钥库不覆盖");
                return (key, BTreeMap::new());
            }
            Err(ReadSecretError::Corrupt(message)) => {
                log::warn!("密钥库格式损坏（{message}），已备份并重新开始");
                backup_corrupted_file(path);
                return (key, BTreeMap::new());
            }
        }
    }

    let path_exists = std::fs::symlink_metadata(path).is_ok();
    if path_exists {
        if let Some((legacy_key, map)) = try_legacy_key(path) {
            return (legacy_key, map);
        }
        let ephemeral_key = derive_key_from(&legacy_host_user_id());
        log::warn!("硬件机器标识暂不可用，保留既有密钥库等待恢复");
        return (ephemeral_key, BTreeMap::new());
    }

    let persisted_id = create_fallback_id(&fallback_path);
    (derive_key_from(&persisted_id), BTreeMap::new())
}

fn try_compat_keys(
    path: &Path,
    fallback_path: &Path,
) -> Option<([u8; 32], BTreeMap<String, String>)> {
    if let Some(fallback_id) = read_fallback_id(fallback_path) {
        let fallback_key = derive_key_from(&fallback_id);
        if let Ok(map) = read_file(path, &fallback_key) {
            return Some((fallback_key, map));
        }
    }
    try_legacy_key(path)
}

fn try_legacy_key(path: &Path) -> Option<([u8; 32], BTreeMap<String, String>)> {
    let legacy_key = derive_key_from(&legacy_host_user_id());
    read_file(path, &legacy_key)
        .ok()
        .map(|map| (legacy_key, map))
}

fn fallback_id_path(path: &Path) -> PathBuf {
    path.with_extension("id")
}

fn read_fallback_id(path: &Path) -> Option<String> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    (trimmed.len() >= 16).then(|| trimmed.to_string())
}

fn create_fallback_id(path: &Path) -> String {
    let id = random_hex(16);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if crate::services::engine::write_private_file(path, id.as_bytes(), true).is_ok() {
        return id;
    }
    legacy_host_user_id()
}

fn backup_corrupted_file(path: &Path) {
    let base_backup = path.with_extension("enc.bak");
    let target = if std::fs::symlink_metadata(&base_backup).is_err() {
        base_backup
    } else {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        path.with_extension(format!("enc.bak.{ts}"))
    };
    let _ = std::fs::rename(path, target);
}

fn derive_key_from(machine: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(KEY_CONTEXT.as_bytes());
    hasher.update(machine.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn platform_machine_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = crate::platform::hidden_command("ioreg")
            .args(["-rd1", "-c", "IOPlatformExpertDevice"])
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(index) = text.find("IOPlatformUUID") {
                let rest = &text[index..];
                if let Some(uuid) = rest.split('"').nth(3) {
                    let trimmed = uuid.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
            if let Ok(content) = std::fs::read_to_string(path) {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(output) = crate::platform::hidden_command("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Cryptography",
                "/v",
                "MachineGuid",
            ])
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(last) = text.split_whitespace().last() {
                if last.len() > 8 {
                    return Some(last.to_string());
                }
            }
        }
    }
    None
}

fn legacy_host_user_id() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "labvpn-host".to_string());
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "labvpn-user".to_string());
    format!("{host}-{user}")
}

fn read_file(path: &Path, key: &[u8; 32]) -> Result<BTreeMap<String, String>, ReadSecretError> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(ReadSecretError::Io(format!("读取元信息失败: {err}"))),
    };
    if metadata.file_type().is_symlink() {
        return Err(ReadSecretError::Io("拒绝读取符号链接密钥库".to_string()));
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|err| ReadSecretError::Io(format!("读取失败: {err}")))?;
    if raw.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let file: SecretFile = serde_json::from_str(&raw)
        .map_err(|err| ReadSecretError::Corrupt(format!("格式非法: {err}")))?;
    if file.version != FILE_VERSION {
        return Err(ReadSecretError::Corrupt(format!(
            "版本不支持: {}",
            file.version
        )));
    }
    let engine = base64::engine::general_purpose::STANDARD;
    let nonce = engine
        .decode(file.nonce.as_bytes())
        .map_err(|err| ReadSecretError::Corrupt(format!("nonce 解码失败: {err}")))?;
    if nonce.len() != 12 {
        return Err(ReadSecretError::Corrupt("nonce 长度非法".to_string()));
    }
    let data = engine
        .decode(file.data.as_bytes())
        .map_err(|err| ReadSecretError::Corrupt(format!("数据解码失败: {err}")))?;
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|err| ReadSecretError::Corrupt(format!("密钥非法: {err}")))?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce), data.as_ref())
        .map_err(|_| {
            ReadSecretError::DecryptMismatch("解密失败（密钥不匹配或文件被篡改）".to_string())
        })?;
    serde_json::from_slice(&plaintext)
        .map_err(|err| ReadSecretError::Corrupt(format!("内容解析失败: {err}")))
}

fn persist(path: &Path, key: &[u8; 32], cache: &BTreeMap<String, String>) -> CmdResult<()> {
    let plaintext = serde_json::to_vec(cache)?;
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|err| CommandError::new("secrets", format!("密钥非法: {err}")))?;
    let mut nonce_bytes = [0u8; 12];
    getrandom::fill(&mut nonce_bytes)
        .map_err(|err| CommandError::new("secrets", format!("随机数生成失败: {err}")))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_ref())
        .map_err(|_| CommandError::new("secrets", "加密失败"))?;
    let engine = base64::engine::general_purpose::STANDARD;
    let file = SecretFile {
        version: FILE_VERSION,
        nonce: engine.encode(nonce_bytes),
        data: engine.encode(ciphertext),
    };
    let serialized = serde_json::to_string_pretty(&file)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("enc.tmp");
    crate::services::engine::write_private_file(&tmp, serialized.as_bytes(), true)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypted_store() {
        let dir = std::env::temp_dir().join(format!("labvpn-secrets-test-{}", random_uuid()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("secrets.enc");
        let store = SecretStore::load(path.clone());
        store.set("ssh.password", "s3cr3t").expect("set");
        assert!(store.contains("ssh.password"));
        drop(store);
        let reloaded = SecretStore::load(path.clone());
        assert_eq!(reloaded.get("ssh.password").as_deref(), Some("s3cr3t"));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn generates_random_hex() {
        let first = random_hex(16);
        let second = random_hex(16);
        assert_eq!(first.len(), 32);
        assert_ne!(first, second);
    }

    #[test]
    fn read_file_distinguishes_decrypt_mismatch_and_corrupt_json() {
        let dir = std::env::temp_dir().join(format!("labvpn-secrets-err-{}", random_uuid()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("secrets.enc");
        let k1 = derive_key_from("machine-a");
        let k2 = derive_key_from("machine-b");
        let mut data = BTreeMap::new();
        data.insert("a".into(), "b".into());
        persist(&path, &k1, &data).expect("persist");
        assert!(matches!(
            read_file(&path, &k2),
            Err(ReadSecretError::DecryptMismatch(_))
        ));

        std::fs::write(&path, "{not-json").expect("write corrupt");
        assert!(matches!(
            read_file(&path, &k1),
            Err(ReadSecretError::Corrupt(_))
        ));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn backup_corrupted_file_never_overwrites_existing_backup() {
        let dir = std::env::temp_dir().join(format!("labvpn-secrets-bak-{}", random_uuid()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("secrets.enc");
        let first_bak = path.with_extension("enc.bak");
        std::fs::write(&first_bak, "important-first-backup").expect("write bak");
        std::fs::write(&path, "{corrupt").expect("write corrupt");

        backup_corrupted_file(&path);

        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(&first_bak).expect("read first bak"),
            "important-first-backup"
        );
        let timestamped: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("secrets.enc.bak.")
            })
            .collect();
        assert_eq!(timestamped.len(), 1);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
