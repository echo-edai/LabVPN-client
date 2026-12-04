//! 应用更新检查与安装包下载：请求 GitHub Releases 列表并挑选比当前版本新的 Release。
//!
//! 网络请求在本模块完成；版本比较与附件选择逻辑在 [`labvpn_core::update`]（可单测）。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::dto::OperationResult;
use crate::error::{CmdResult, CommandError};
use crate::platform;

/// 项目 Releases 列表。
const RELEASES_URL: &str =
    "https://api.github.com/repos/echo-edai/LabVPN-client/releases?per_page=30";
/// Release 说明最多回传的字符数（避免超长 Markdown 撑爆前端）。
const MAX_NOTES_CHARS: usize = 4000;
/// 安装包最大下载体积（256 MiB）。
const MAX_ASSET_BYTES: usize = 256 * 1024 * 1024;

/// 一次更新检查的结果（前端用于展示更新提示）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// 当前应用版本
    pub current: String,
    /// 远端最新版本（`x.y.z`，若当前本地构建高于远端则保持 `current`）
    pub latest: String,
    /// 是否存在比当前版本更新的发布
    pub has_update: bool,
    /// Release 页面地址
    pub release_url: String,
    /// Release 标题
    pub release_name: Option<String>,
    /// Release 说明（Markdown 原文，已截断）
    pub notes: Option<String>,
    /// 发布时间（RFC3339）
    pub published_at: Option<String>,
    /// 是否为预发布
    pub prerelease: bool,
    /// 匹配当前平台的安装包直链
    pub download_url: Option<String>,
    /// 安装包文件名
    pub asset_name: Option<String>,
    /// 安装包大小（字节）
    pub asset_size: Option<u64>,
}

fn build_client(proxy_port: Option<u16>, timeout: Duration) -> CmdResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!("LabVPN/", env!("CARGO_PKG_VERSION")))
        .timeout(timeout);
    if let Some(port) = proxy_port {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))
            .map_err(|err| CommandError::new("update", format!("构造代理客户端失败: {err}")))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|err| CommandError::new("update", format!("初始化更新客户端失败: {err}")))
}

async fn send_with_proxy_fallback(
    url: &str,
    mixed_port: Option<u16>,
    timeout: Duration,
) -> CmdResult<reqwest::Response> {
    let direct_err = match build_client(None, timeout)?.get(url).send().await {
        Ok(resp) => return Ok(resp),
        Err(err) => err,
    };
    if let Some(port) = mixed_port {
        if let Ok(client) = build_client(Some(port), timeout) {
            if let Ok(resp) = client.get(url).send().await {
                return Ok(resp);
            }
        }
    }
    Err(CommandError::new(
        "update",
        format!("检查更新失败（网络不可达，或 GitHub 被阻断）: {direct_err}"),
    ))
}

/// 检查更新。
///
/// - `current`：当前应用版本（由命令层传入 `env!("CARGO_PKG_VERSION")`）。
/// - 无更新时返回 `has_update = false`，且 `latest` 至少不低于 `current`。
pub async fn check(current: &str, mixed_port: Option<u16>) -> CmdResult<UpdateInfo> {
    let response =
        send_with_proxy_fallback(RELEASES_URL, mixed_port, Duration::from_secs(12)).await?;

    let status = response.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err(CommandError::new(
            "update",
            "检查更新失败：GitHub API 请求过于频繁，请稍后再试",
        ));
    }
    if !status.is_success() {
        return Err(CommandError::new(
            "update",
            format!("检查更新失败：GitHub API 返回 HTTP {status}"),
        ));
    }

    let payload: serde_json::Value = response
        .json()
        .await
        .map_err(|err| CommandError::new("update", format!("解析更新信息失败: {err}")))?;

    let current_ver = labvpn_core::update::Version::parse(current);
    let latest = labvpn_core::update::pick_latest(&payload, current);
    let Some(candidate) = latest else {
        // 没有比当前更新的 Release：如果远端最新低于当前（本地/预编译新版本），显示当前版本避免误导。
        let remote_latest = payload.as_array().and_then(|items| {
            items
                .iter()
                .filter_map(labvpn_core::update::parse_release)
                .max_by(|left, right| left.version.cmp(&right.version))
        });
        let display_latest = match (&remote_latest, current_ver) {
            (Some(remote), Some(cur)) if remote.version >= cur => remote.version.to_normalized(),
            _ => current.to_string(),
        };
        return Ok(UpdateInfo {
            current: current.to_string(),
            latest: display_latest,
            has_update: false,
            release_url: remote_latest
                .as_ref()
                .map(|item| item.url.clone())
                .unwrap_or_default(),
            release_name: remote_latest.and_then(|item| item.name),
            notes: None,
            published_at: None,
            prerelease: false,
            download_url: None,
            asset_name: None,
            asset_size: None,
        });
    };

    let notes = candidate.notes.map(|notes| truncate_notes(&notes));
    let picked_asset = labvpn_core::update::pick_asset(
        &candidate.assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
    );

    Ok(UpdateInfo {
        current: current.to_string(),
        latest: candidate.version.to_normalized(),
        has_update: true,
        release_url: candidate.url,
        release_name: candidate.name,
        notes,
        published_at: candidate.published_at,
        prerelease: candidate.prerelease,
        download_url: picked_asset.map(|a| a.download_url.clone()),
        asset_name: picked_asset.map(|a| a.name.clone()),
        asset_size: picked_asset.map(|a| a.size),
    })
}

/// 下载 GitHub Release 安装包并打开它（仅允许受信任的 GitHub Release 域名）。
pub async fn download_and_open(
    url: &str,
    asset_name: &str,
    data_dir: &Path,
    mixed_port: Option<u16>,
) -> CmdResult<OperationResult> {
    let parsed =
        tauri::Url::parse(url).map_err(|_| CommandError::new("update", "无效的更新下载地址"))?;
    let host = parsed.host_str().unwrap_or_default();
    let allowed_host = host == "github.com" || host.ends_with(".githubusercontent.com");
    if parsed.scheme() != "https" || !allowed_host {
        return Err(CommandError::new(
            "update",
            "仅允许从 GitHub Release 官方地址下载安装包",
        ));
    }
    let clean_name = Path::new(asset_name)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.contains(".."))
        .ok_or_else(|| CommandError::new("update", "无效的安装包文件名"))?;

    let target_dir = download_dir(data_dir);
    std::fs::create_dir_all(&target_dir)?;
    let target_path = target_dir.join(clean_name);
    let tmp_path = target_dir.join(format!("{clean_name}.downloading"));

    let response = send_with_proxy_fallback(url, mixed_port, Duration::from_secs(180)).await?;
    if !response.status().is_success() {
        return Err(CommandError::new(
            "update",
            format!("下载安装包失败：HTTP {}", response.status()),
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|err| CommandError::new("update", format!("读取安装包数据失败: {err}")))?;
    if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES {
        return Err(CommandError::new("update", "安装包体积异常，已取消"));
    }
    std::fs::write(&tmp_path, &bytes)?;
    std::fs::rename(&tmp_path, &target_path)?;
    platform::open_path(&target_path).map_err(|err| CommandError::new("update", err))?;

    Ok(OperationResult {
        ok: true,
        message: format!("已下载并打开 {clean_name}"),
        detail: Some(target_path.display().to_string()),
    })
}

fn download_dir(data_dir: &Path) -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let downloads = PathBuf::from(home).join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
    }
    data_dir.join("updates")
}

/// 截断过长的 Release 说明（按字符而非字节，避免切坏中文）。
fn truncate_notes(notes: &str) -> String {
    if notes.chars().count() <= MAX_NOTES_CHARS {
        return notes.to_string();
    }
    let mut truncated: String = notes.chars().take(MAX_NOTES_CHARS).collect();
    truncated.push_str("\n\n…（完整说明见 Release 页面）");
    truncated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_long_notes_without_breaking_chars() {
        let short = "短说明";
        assert_eq!(truncate_notes(short), short);

        let long = "更".repeat(MAX_NOTES_CHARS + 10);
        let truncated = truncate_notes(&long);
        assert!(truncated.contains("完整说明见 Release 页面"));
        assert_eq!(
            truncated.chars().filter(|ch| *ch == '更').count(),
            MAX_NOTES_CHARS
        );
    }
}
