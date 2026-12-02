//! aTrust 浏览器认证和二次验证。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use labvpn_core::config::CampusVpnConfig;
use serde::Deserialize;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

use crate::error::{CmdResult, CommandError};
use crate::events;

pub(super) const AUTH_TIMEOUT: Duration = Duration::from_secs(300);
pub(super) const BRIDGE_VERSION: &str = "-labvpn-a1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Challenge {
    kind: ChallengeKind,
    login_url: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Clone, Copy, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChallengeKind {
    Cas,
    Oauth2,
    Sms,
    Totp,
    Radius,
    Device,
}

type ReplySlot = Arc<Mutex<Option<oneshot::Sender<Option<String>>>>>;

fn reply(slot: &ReplySlot, value: Option<String>) -> bool {
    slot.lock()
        .ok()
        .and_then(|mut sender| sender.take())
        .is_some_and(|sender| sender.send(value).is_ok())
}

#[derive(Clone, serde::Serialize)]
struct CodePrompt {
    id: String,
    kind: ChallengeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

#[derive(Default)]
pub(super) struct AuthUi {
    pending: Arc<Mutex<Option<(String, ReplySlot)>>>,
    active: Arc<Mutex<Vec<(String, ReplySlot)>>>,
}

impl AuthUi {
    pub(super) fn answer(&self, id: &str, code: Option<String>) -> CmdResult<()> {
        let slot = self
            .pending
            .lock()
            .ok()
            .and_then(|pending| {
                pending
                    .as_ref()
                    .filter(|(current, _)| current == id)
                    .cloned()
            })
            .map(|(_, slot)| slot)
            .ok_or_else(|| error("验证请求已结束 / The verification request has expired"))?;
        let code = code.map(|value| value.trim().to_string());
        if code.as_ref().is_some_and(|value| {
            value.is_empty()
                || value.len() > 128
                || value.contains(['\r', '\n', '\0'])
                || value.starts_with('$')
        }) {
            return Err(error(
                "请输入有效的验证码 / Enter a valid verification code",
            ));
        }
        if !reply(&slot, code) {
            return Err(error(
                "验证请求已结束 / The verification request has expired",
            ));
        }
        Ok(())
    }

    pub(super) fn cancel_all(&self, app: &AppHandle) {
        if let Ok(mut pending) = self.pending.lock() {
            if let Some((id, slot)) = pending.take() {
                reply(&slot, None);
                let _ = app.emit_to("main", events::VPN_AUTH_DONE, id);
            }
        }
        if let Ok(mut active) = self.active.lock() {
            for (_id, slot) in active.drain(..) {
                reply(&slot, None);
            }
        }
    }

    pub(super) async fn handle(
        &self,
        app: &AppHandle,
        config: &CampusVpnConfig,
        challenge: Challenge,
        interactive: bool,
    ) -> CmdResult<String> {
        if !interactive {
            return Err(error("aTrust 会话需要重新登录，请打开 LabVPN 手动连接 / Sign in to aTrust again from LabVPN"));
        }
        let (sender, receiver) = oneshot::channel();
        let slot = Arc::new(Mutex::new(Some(sender)));
        let id = uuid::Uuid::new_v4().simple().to_string();
        if let Ok(mut active) = self.active.lock() {
            active.push((id.clone(), Arc::clone(&slot)));
        }
        let window = match challenge.kind {
            ChallengeKind::Cas | ChallengeKind::Oauth2 => Some(open_login(
                app,
                config,
                challenge.kind,
                challenge.login_url.as_deref(),
                &id,
                &slot,
            )?),
            _ => {
                if let Ok(mut pending) = self.pending.lock() {
                    if let Some((prev_id, prev_slot)) = pending.take() {
                        reply(&prev_slot, None);
                        let _ = app.emit_to("main", events::VPN_AUTH_DONE, prev_id);
                    }
                    *pending = Some((id.clone(), Arc::clone(&slot)));
                }
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.show();
                    let _ = main.unminimize();
                    let _ = main.set_focus();
                }
                let _ = app.emit_to(
                    "main",
                    events::VPN_AUTH,
                    CodePrompt {
                        id: id.clone(),
                        kind: challenge.kind,
                        message: challenge.message.clone(),
                    },
                );
                None
            }
        };
        let _cleanup = PromptCleanup {
            app,
            pending: &self.pending,
            active: &self.active,
            id,
            window,
        };
        match tokio::time::timeout(AUTH_TIMEOUT, receiver).await {
            Ok(Ok(Some(value))) => Ok(value),
            Ok(_) => Err(error("已取消 aTrust 认证 / aTrust authentication canceled")),
            Err(_) => Err(error(
                "等待 aTrust 认证超时 / aTrust authentication timed out",
            )),
        }
    }
}

struct PromptCleanup<'a> {
    app: &'a AppHandle,
    pending: &'a Mutex<Option<(String, ReplySlot)>>,
    active: &'a Mutex<Vec<(String, ReplySlot)>>,
    id: String,
    window: Option<WebviewWindow>,
}

impl Drop for PromptCleanup<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.lock() {
            active.retain(|(cur, _)| cur != &self.id);
        }
        if let Some(window) = &self.window {
            let _ = window.destroy();
        } else {
            if let Ok(mut pending) = self.pending.lock() {
                if pending.as_ref().is_some_and(|(cur, _)| cur == &self.id) {
                    pending.take();
                }
            }
            let _ = self
                .app
                .emit_to("main", events::VPN_AUTH_DONE, self.id.clone());
        }
    }
}

fn is_allowed_auth_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "fudan.edu.cn"
        || host.ends_with(".fudan.edu.cn")
        || matches!(
            host.as_str(),
            "open.weixin.qq.com" | "wx.qq.com" | "res.wx.qq.com" | "long.open.weixin.qq.com"
        )
}

fn is_allowed_auth_url(url: &Url, gateway_origin: &str, login_origin: &str) -> bool {
    if !is_https(url) {
        return false;
    }
    let origin = url.origin().ascii_serialization();
    if origin == gateway_origin || origin == login_origin {
        return true;
    }
    url.host_str().is_some_and(is_allowed_auth_host)
}

fn open_login(
    app: &AppHandle,
    config: &CampusVpnConfig,
    kind: ChallengeKind,
    login_url: Option<&str>,
    id: &str,
    slot: &ReplySlot,
) -> CmdResult<WebviewWindow> {
    let gateway = Url::parse(&format!(
        "https://{}:{}/",
        config.server.trim(),
        config.port
    ))
    .map_err(|_| error("aTrust 网关地址无效 / Invalid aTrust gateway"))?;
    let login = login_url
        .and_then(|value| Url::parse(value).ok())
        .filter(is_https)
        .ok_or_else(|| error("网关未返回有效的 HTTPS 登录页面 / The gateway did not provide a valid HTTPS login page"))?;
    let login_origin = login.origin().ascii_serialization();
    let gateway_origin = gateway.origin().ascii_serialization();
    let nav_gateway = gateway.clone();
    let nav_gateway_origin = gateway_origin.clone();
    let nav_login_origin = login_origin.clone();
    let callback_slot = Arc::clone(slot);

    let window_label = format!("campus-login-{id}");
    let app_for_popup = app.clone();
    let label_for_popup = window_label.clone();
    let popup_gateway = gateway.clone();
    let popup_slot = Arc::clone(slot);

    let window = WebviewWindowBuilder::new(app, window_label, WebviewUrl::External(login))
        .title("aTrust · LabVPN")
        .inner_size(1040.0, 740.0)
        .center()
        .incognito(true)
        .on_navigation(move |url| {
            if valid_callback(url, &nav_gateway, kind) {
                reply(&callback_slot, Some(url.as_str().to_string()));
                return false;
            }
            is_allowed_auth_url(url, &nav_gateway_origin, &nav_login_origin)
        })
        .on_new_window(move |url, _features| {
            if valid_callback(&url, &popup_gateway, kind) {
                reply(&popup_slot, Some(url.as_str().to_string()));
                return NewWindowResponse::Deny;
            }
            if is_allowed_auth_url(&url, &gateway_origin, &login_origin) {
                if let Some(existing) = app_for_popup.get_webview_window(&label_for_popup) {
                    let _ = existing.navigate(url);
                }
            }
            NewWindowResponse::Deny
        })
        .build()
        .map_err(|_| error("无法打开 aTrust 登录窗口 / Could not open the aTrust login window"))?;
    let cancel_slot = Arc::clone(slot);
    window.on_window_event(move |event| {
        if matches!(
            event,
            tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
        ) {
            reply(&cancel_slot, None);
        }
    });
    Ok(window)
}

fn is_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

fn valid_callback(url: &Url, gateway: &Url, kind: ChallengeKind) -> bool {
    let (path, field) = match kind {
        ChallengeKind::Cas => ("/passport/v1/auth/cas", "ticket"),
        ChallengeKind::Oauth2 => ("/passport/v1/auth/httpsOauth2", "code"),
        _ => return false,
    };
    is_https(url)
        && url.origin() == gateway.origin()
        && url.path() == path
        && url.fragment().is_none()
        && url.as_str().len() <= 8192
        && url.query_pairs().filter(|(key, _)| key == field).count() == 1
        && url
            .query_pairs()
            .any(|(key, value)| key == field && !value.is_empty())
}

fn error(message: &str) -> CommandError {
    CommandError::new("vpnAuth", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_requires_the_exact_gateway_and_expected_single_token() {
        let gateway = Url::parse("https://vpn.example.test:9443").unwrap();
        for (url, expected) in [
            (
                "https://vpn.example.test:9443/passport/v1/auth/cas?ticket=example",
                true,
            ),
            (
                "https://vpn.example.test:9443/passport/v1/auth/cas?ticket=",
                false,
            ),
            (
                "https://vpn.example.test:9443/passport/v1/auth/cas?ticket=a&ticket=b",
                false,
            ),
            (
                "https://vpn.example.test:9443/passport/v1/auth/cas?code=a",
                false,
            ),
            (
                "https://vpn.example.test/passport/v1/auth/cas?ticket=a",
                false,
            ),
            (
                "https://other.example.test:9443/passport/v1/auth/cas?ticket=a",
                false,
            ),
            (
                "https://name@vpn.example.test:9443/passport/v1/auth/cas?ticket=a",
                false,
            ),
            (
                "http://vpn.example.test:9443/passport/v1/auth/cas?ticket=a",
                false,
            ),
        ] {
            assert_eq!(
                valid_callback(&Url::parse(url).unwrap(), &gateway, ChallengeKind::Cas),
                expected
            );
        }
    }

    #[test]
    fn challenge_and_code_prompt_support_device_and_message() {
        let challenge: Challenge =
            serde_json::from_str(r#"{"kind":"device","message":"1) MacBook\nenter number:"}"#)
                .unwrap();
        assert!(matches!(challenge.kind, ChallengeKind::Device));
        assert_eq!(
            challenge.message.as_deref(),
            Some("1) MacBook\nenter number:")
        );
        let prompt = CodePrompt {
            id: "abc".into(),
            kind: challenge.kind,
            message: challenge.message,
        };
        let json = serde_json::to_value(&prompt).unwrap();
        assert_eq!(json["kind"], "device");
        assert_eq!(json["message"], "1) MacBook\nenter number:");

        let sms_prompt = CodePrompt {
            id: "def".into(),
            kind: ChallengeKind::Sms,
            message: None,
        };
        let sms_json = serde_json::to_value(&sms_prompt).unwrap();
        assert_eq!(sms_json["kind"], "sms");
        assert!(sms_json.get("message").is_none());
    }

    #[test]
    fn allowed_auth_urls_cover_fudan_sso_and_wechat_and_reject_http_or_unknown() {
        let gateway = Url::parse("https://vpn.fudan.edu.cn/")
            .unwrap()
            .origin()
            .ascii_serialization();
        let login = Url::parse("https://auth.example.test/login")
            .unwrap()
            .origin()
            .ascii_serialization();
        for (raw, expected) in [
            (
                "https://vpn.fudan.edu.cn/passport/v1/public/authConfig",
                true,
            ),
            ("https://auth.example.test/step2", true),
            (
                "https://uis.fudan.edu.cn/authserver/login?service=abc",
                true,
            ),
            (
                "https://id.fudan.edu.cn/idp/profile/SAML2/Redirect/SSO",
                true,
            ),
            (
                "https://open.weixin.qq.com/connect/qrconnect?appid=123",
                true,
            ),
            ("https://long.open.weixin.qq.com/connect/l/qrconnect", true),
            (
                "https://res.wx.qq.com/connect/zh_CN/htmledition/js/wxLogin.js",
                true,
            ),
            ("http://uis.fudan.edu.cn/login", false),
            ("https://evil.example.org/phish", false),
            ("https://user@uis.fudan.edu.cn/login", false),
        ] {
            let url = Url::parse(raw).unwrap();
            assert_eq!(
                is_allowed_auth_url(&url, &gateway, &login),
                expected,
                "{raw}"
            );
        }
    }
}
