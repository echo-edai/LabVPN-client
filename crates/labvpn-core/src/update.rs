//! 更新检查的纯逻辑：版本号解析、比较与 GitHub Release 列表的挑选。
//!
//! 网络请求在应用层 [`services::update`]，这里只做可单测的纯计算。

use serde::Deserialize;
use serde_json::Value;

/// 语义化版本（只比较 `major.minor.patch`，忽略 `-pre`/`+build` 后缀）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Version {
    /// 主版本号
    pub major: u64,
    /// 次版本号
    pub minor: u64,
    /// 修订号
    pub patch: u64,
}

impl Version {
    /// 解析版本号。接受 `1.2.3`、`v1.2.3`、`V1.2.3`、`1.2`、`1.2.3-pre.1` 等写法。
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let core = stripped.split(['-', '+']).next().unwrap_or(stripped).trim();
        if core.is_empty() {
            return None;
        }
        let mut numbers = [0u64; 3];
        for (index, part) in core.split('.').enumerate() {
            if index >= numbers.len() || part.is_empty() {
                return None;
            }
            numbers[index] = part.parse::<u64>().ok()?;
        }
        Some(Self {
            major: numbers[0],
            minor: numbers[1],
            patch: numbers[2],
        })
    }

    /// 规范化为 `x.y.z` 字符串。
    pub fn to_normalized(self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    /// `self` 是否比 `other` 新。
    pub fn is_newer_than(self, other: Self) -> bool {
        self > other
    }
}

/// Release 附件信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// 文件名
    pub name: String,
    /// 下载地址
    pub download_url: String,
    /// 文件大小（字节）
    pub size: u64,
}

/// 一个可供升级的 Release 候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseCandidate {
    /// 原始 tag，如 `v0.1.10`
    pub tag: String,
    /// 解析后的版本
    pub version: Version,
    /// Release 标题
    pub name: Option<String>,
    /// Release 页面地址
    pub url: String,
    /// Release 说明（Markdown 原文）
    pub notes: Option<String>,
    /// 发布时间（RFC3339）
    pub published_at: Option<String>,
    /// 是否为预发布
    pub prerelease: bool,
    /// 附件列表
    pub assets: Vec<ReleaseAsset>,
}

/// 解析单个 GitHub release JSON；draft 或版本号不可解析时返回 `None`。
pub fn parse_release(value: &Value) -> Option<ReleaseCandidate> {
    if value.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let tag = value.get("tag_name")?.as_str()?.trim().to_string();
    let version = Version::parse(&tag)?;
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.trim().to_string();
                    let download_url = item
                        .get("browser_download_url")?
                        .as_str()?
                        .trim()
                        .to_string();
                    if name.is_empty() || !download_url.starts_with("https://") {
                        return None;
                    }
                    let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
                    Some(ReleaseAsset {
                        name,
                        download_url,
                        size,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(ReleaseCandidate {
        tag,
        version,
        name: value
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string),
        url: value
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        notes: value
            .get("body")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|body| !body.is_empty())
            .map(str::to_string),
        published_at: value
            .get("published_at")
            .and_then(Value::as_str)
            .map(str::to_string),
        prerelease: value
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        assets,
    })
}

/// 按运行平台挑选最合适的安装包附件。
pub fn pick_asset<'a>(
    assets: &'a [ReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<&'a ReleaseAsset> {
    let find_by = |predicate: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|asset| predicate(&asset.name.to_ascii_lowercase()))
    };
    match os {
        "macos" => {
            if arch == "aarch64" {
                find_by(&|n| n.ends_with(".dmg") && (n.contains("aarch64") || n.contains("arm64")))
                    .or_else(|| find_by(&|n| n.ends_with(".app.tar.gz") && n.contains("aarch64")))
                    .or_else(|| find_by(&|n| n.ends_with(".dmg")))
            } else {
                find_by(&|n| n.ends_with(".dmg") && (n.contains("x64") || n.contains("x86_64")))
                    .or_else(|| find_by(&|n| n.ends_with(".app.tar.gz") && n.contains("x64")))
                    .or_else(|| find_by(&|n| n.ends_with(".dmg")))
            }
        }
        "windows" => find_by(&|n| n.ends_with("-setup.exe"))
            .or_else(|| find_by(&|n| n.ends_with(".msi")))
            .or_else(|| find_by(&|n| n.ends_with(".exe"))),
        "linux" => find_by(&|n| n.ends_with(".appimage"))
            .or_else(|| find_by(&|n| n.ends_with(".deb")))
            .or_else(|| find_by(&|n| n.ends_with(".rpm"))),
        _ => None,
    }
}

/// 从 GitHub `/releases` 返回的 JSON 数组里挑选**比当前版本新**的最新 Release。
///
/// 忽略 draft；预发布版本（本项目的 Release 都是 pre-release）也会参与比较。
pub fn pick_latest(releases: &Value, current: &str) -> Option<ReleaseCandidate> {
    let current = Version::parse(current)?;
    releases
        .as_array()?
        .iter()
        .filter_map(parse_release)
        .filter(|candidate| candidate.version.is_newer_than(current))
        .max_by(|left, right| left.version.cmp(&right.version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_common_version_formats() {
        assert_eq!(
            Version::parse("v1.2.3"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 3
            })
        );
        assert_eq!(
            Version::parse("1.10.0").map(Version::to_normalized),
            Some("1.10.0".into())
        );
        assert_eq!(
            Version::parse("0.1").map(Version::to_normalized),
            Some("0.1.0".into())
        );
        assert_eq!(
            Version::parse("v0.1.10-pre.1").map(Version::to_normalized),
            Some("0.1.10".into())
        );
        assert_eq!(Version::parse(""), None);
        assert_eq!(Version::parse("v"), None);
        assert_eq!(Version::parse("v1.x.0"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        let newer = Version::parse("0.1.10").expect("parse");
        let older = Version::parse("0.1.9").expect("parse");
        assert!(newer.is_newer_than(older));
        assert!(!older.is_newer_than(newer));
        assert!(!newer.is_newer_than(newer));
    }

    #[test]
    fn pick_latest_skips_drafts_and_old_versions() {
        let releases = json!([
            {
                "tag_name": "v0.1.12",
                "draft": true,
                "prerelease": true,
                "html_url": "https://example.com/draft"
            },
            {
                "tag_name": "v0.1.11",
                "draft": false,
                "prerelease": true,
                "name": "LabVPN v0.1.11",
                "body": "notes 0.1.11",
                "html_url": "https://example.com/0.1.11",
                "published_at": "2026-10-24T00:00:00Z"
            },
            {
                "tag_name": "v0.1.10",
                "draft": false,
                "prerelease": true,
                "html_url": "https://example.com/0.1.10"
            },
            {
                "tag_name": "nightly",
                "draft": false,
                "prerelease": false
            }
        ]);
        let latest = pick_latest(&releases, "0.1.10").expect("latest");
        assert_eq!(latest.tag, "v0.1.11");
        assert_eq!(latest.version.to_normalized(), "0.1.11");
        assert_eq!(latest.url, "https://example.com/0.1.11");
        assert_eq!(latest.notes.as_deref(), Some("notes 0.1.11"));
        assert!(latest.prerelease);

        // 已是最新（或更新）时不返回候选。
        assert!(pick_latest(&releases, "0.1.11").is_none());
        assert!(pick_latest(&releases, "0.2.0").is_none());
    }

    #[test]
    fn pick_latest_handles_payload_errors() {
        assert!(pick_latest(&json!({"message": "rate limited"}), "0.1.0").is_none());
        assert!(pick_latest(&json!([]), "0.1.0").is_none());
        assert!(pick_latest(&json!([]), "not-a-version").is_none());
    }

    #[test]
    fn picks_platform_installer_asset() {
        let assets = vec![
            ReleaseAsset {
                name: "LabVPN_0.2.1_aarch64.dmg".into(),
                download_url: "https://github.com/example/LabVPN_0.2.1_aarch64.dmg".into(),
                size: 100,
            },
            ReleaseAsset {
                name: "LabVPN_0.2.1_x64.dmg".into(),
                download_url: "https://github.com/example/LabVPN_0.2.1_x64.dmg".into(),
                size: 100,
            },
            ReleaseAsset {
                name: "LabVPN_0.2.1_x64-setup.exe".into(),
                download_url: "https://github.com/example/LabVPN_0.2.1_x64-setup.exe".into(),
                size: 100,
            },
            ReleaseAsset {
                name: "LabVPN_0.2.1_amd64.AppImage".into(),
                download_url: "https://github.com/example/LabVPN_0.2.1_amd64.AppImage".into(),
                size: 100,
            },
        ];
        assert_eq!(
            pick_asset(&assets, "macos", "aarch64").map(|a| a.name.as_str()),
            Some("LabVPN_0.2.1_aarch64.dmg")
        );
        assert_eq!(
            pick_asset(&assets, "macos", "x86_64").map(|a| a.name.as_str()),
            Some("LabVPN_0.2.1_x64.dmg")
        );
        assert_eq!(
            pick_asset(&assets, "windows", "x86_64").map(|a| a.name.as_str()),
            Some("LabVPN_0.2.1_x64-setup.exe")
        );
        assert_eq!(
            pick_asset(&assets, "linux", "x86_64").map(|a| a.name.as_str()),
            Some("LabVPN_0.2.1_amd64.AppImage")
        );
    }
}
