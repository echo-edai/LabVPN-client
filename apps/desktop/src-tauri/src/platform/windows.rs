//! Windows 平台实现：netsh / registry / PowerShell。

use super::run_command;
use labvpn_core::probe::{self, InterfaceInfo};

/// 默认出口网卡。PowerShell 只输出 ifIndex，避免中文 InterfaceAlias 的编码差异。
pub fn default_interface() -> Option<String> {
    let output = run_command(
        "powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | ForEach-Object { $_.ifIndex }",
        ],
    )?;
    select_non_virtual_route_interface(&output, &probe::collect_interfaces())
}

fn select_non_virtual_route_interface(
    route_indices: &str,
    interfaces: &[InterfaceInfo],
) -> Option<String> {
    route_indices
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .find_map(|index| {
            interfaces
                .iter()
                .find(|interface| interface.index == Some(index) && !interface.is_virtual)
                .map(|interface| interface.name.clone())
        })
}

/// Wi-Fi SSID。
pub fn wifi_ssid() -> Option<String> {
    let output = run_command("netsh", &["wlan", "show", "interfaces"])?;
    for line in output.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("SSID") {
            // 排除 BSSID 行
            if value.trim_start().starts_with(':') {
                let ssid = value.trim_start().trim_start_matches(':').trim();
                if !ssid.is_empty() {
                    return Some(ssid.to_string());
                }
            }
        }
    }
    None
}

const INTERNET_SETTINGS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";

use crate::services::proxy_lease::ProxySetting;

pub fn capture_proxy_settings(port: u16) -> Result<Vec<ProxySetting>, String> {
    let mut settings = Vec::new();
    for (key, applied) in [
        ("ProxyEnable", "1".to_string()),
        ("ProxyServer", format!("127.0.0.1:{port}")),
        ("AutoConfigURL", String::new()),
    ] {
        let mut setting = ProxySetting {
            scope: INTERNET_SETTINGS.into(),
            key: key.into(),
            before: String::new(),
            applied: serde_json::to_string(&Some(applied)).map_err(|err| err.to_string())?,
        };
        setting.before = read_proxy_setting(&setting)?;
        if setting.before != setting.applied {
            settings.push(setting);
        }
    }
    Ok(settings)
}

pub fn read_proxy_setting(setting: &ProxySetting) -> Result<String, String> {
    // PowerShell 区分键缺失与读取失败，避免覆盖未知原值。
    let script = format!(
        r#"$ErrorActionPreference='Stop'; $p=Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'; $v=$p.PSObject.Properties['{}']; if ($null -eq $v) {{ 'null' }} else {{ [string]$v.Value | ConvertTo-Json -Compress }}"#,
        setting.key
    );
    run_command(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", &script],
    )
    .map(|v| v.trim().to_string())
    .ok_or_else(|| "读取 Windows 系统代理失败".into())
}

pub fn write_proxy_setting(setting: &ProxySetting, value: &str) -> Result<(), String> {
    let data: Option<String> = serde_json::from_str(value).map_err(|err| err.to_string())?;
    let output = if let Some(value) = data {
        let kind = if setting.key == "ProxyEnable" {
            "REG_DWORD"
        } else {
            "REG_SZ"
        };
        run_command(
            "reg",
            &[
                "add",
                INTERNET_SETTINGS,
                "/v",
                &setting.key,
                "/t",
                kind,
                "/d",
                &value,
                "/f",
            ],
        )
    } else {
        run_command(
            "reg",
            &["delete", INTERNET_SETTINGS, "/v", &setting.key, "/f"],
        )
    };
    output.ok_or_else(|| "写入 Windows 系统代理失败".to_string())?;
    let script = r#"Add-Type -Namespace LabVPN -Name WinInet -MemberDefinition '[DllImport("wininet.dll")] public static extern bool InternetSetOption(IntPtr hInternet, int option, IntPtr buffer, int length);'; [void][LabVPN.WinInet]::InternetSetOption([IntPtr]::Zero,39,[IntPtr]::Zero,0); [void][LabVPN.WinInet]::InternetSetOption([IntPtr]::Zero,37,[IntPtr]::Zero,0)"#;
    run_command(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    )
    .ok_or_else(|| "设置已写入，但通知系统刷新失败".to_string())?;
    Ok(())
}

pub fn proxy_summary() -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for key in ["ProxyEnable", "ProxyServer", "AutoConfigURL"] {
        let setting = ProxySetting {
            scope: INTERNET_SETTINGS.into(),
            key: key.into(),
            before: String::new(),
            applied: String::new(),
        };
        let value: Option<String> =
            serde_json::from_str(&read_proxy_setting(&setting)?).map_err(|err| err.to_string())?;
        lines.push(format!(
            "{key}: {}",
            if key == "AutoConfigURL" {
                if value.as_deref().unwrap_or_default().is_empty() {
                    "OFF".into()
                } else {
                    "ON".into()
                }
            } else {
                value.unwrap_or_else(|| "OFF".into())
            }
        ));
    }
    lines.push("WPAD / WinHTTP / VPN: 请在系统网络设置中核对".into());
    Ok(lines)
}

/// 当前系统代理端口（仅识别 127.0.0.1）。
pub fn system_proxy_port() -> Option<u16> {
    let output = run_command("reg", &["query", INTERNET_SETTINGS, "/v", "ProxyEnable"])?;
    if !output.to_ascii_lowercase().contains("0x1") {
        return None;
    }
    let server = run_command("reg", &["query", INTERNET_SETTINGS, "/v", "ProxyServer"])?;
    for token in server.split_whitespace() {
        if let Some((host, port)) = token.rsplit_once(':') {
            if host.contains("127.0.0.1") {
                return port.parse::<u16>().ok();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::select_non_virtual_route_interface;
    use labvpn_core::probe::InterfaceInfo;
    use std::net::{IpAddr, Ipv4Addr};

    fn interface(name: &str, index: u32, is_virtual: bool) -> InterfaceInfo {
        InterfaceInfo {
            name: name.to_string(),
            index: Some(index),
            ip: Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, index as u8))),
            prefix: Some(24),
            is_virtual,
        }
    }

    #[test]
    fn skips_virtual_routes_and_keeps_metric_order() {
        let interfaces = [
            interface("Meta", 42, true),
            interface("以太网", 7, false),
            interface("WLAN", 9, false),
        ];
        assert_eq!(
            select_non_virtual_route_interface("42\n7\n9\n", &interfaces),
            Some("以太网".to_string())
        );
    }

    #[test]
    fn returns_none_when_routes_have_no_physical_interface() {
        let interfaces = [interface("Meta", 42, true)];
        assert_eq!(
            select_non_virtual_route_interface("42\ninvalid\n", &interfaces),
            None
        );
    }
}
