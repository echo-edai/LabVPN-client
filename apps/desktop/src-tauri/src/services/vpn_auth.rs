//! aTrust 浏览器认证和二次验证。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use labvpn_core::config::CampusVpnConfig;
use labvpn_core::util;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewWindow};
use tokio::sync::oneshot;

use crate::error::{CmdResult, CommandError};
use crate::events;

use super::login_window::{self, Visit};

pub(super) const AUTH_TIMEOUT: Duration = Duration::from_secs(300);
pub(super) const BRIDGE_VERSION: &str = "-labvpn-a3";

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

/// 统一认证页面可能跳转的扫码和第三方登录站点（微信、企业微信、QQ）。
const SIGN_IN_PROVIDERS: [&str; 7] = [
    "open.weixin.qq.com",
    "long.open.weixin.qq.com",
    "wx.qq.com",
    "res.wx.qq.com",
    "open.work.weixin.qq.com",
    "login.work.weixin.qq.com",
    "graph.qq.com",
];
/// QQ 登录按业务使用不同子域。
const SIGN_IN_PROVIDER_SUFFIXES: [&str; 2] = [".ptlogin2.qq.com", ".ptlogin2.graph.qq.com"];

/// 登录窗口可以访问的站点：网关、登录页、两者所属学校的其他站点，以及第三方登录。
struct SignInSites {
    origins: [String; 2],
    schools: Vec<String>,
}

impl SignInSites {
    fn new(gateway: &Url, login: &Url) -> Self {
        let sites = [gateway, login];
        Self {
            origins: sites.map(|url| url.origin().ascii_serialization()),
            schools: sites
                .into_iter()
                .filter_map(|url| url.host_str().and_then(util::registrable_domain))
                .collect(),
        }
    }

    fn allows(&self, url: &Url) -> bool {
        if !is_https(url) {
            return false;
        }
        if self.origins.contains(&url.origin().ascii_serialization()) {
            return true;
        }
        url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            SIGN_IN_PROVIDERS.contains(&host)
                || SIGN_IN_PROVIDER_SUFFIXES
                    .iter()
                    .any(|suffix| host.ends_with(suffix))
                || util::registrable_domain(host)
                    .is_some_and(|domain| self.schools.contains(&domain))
        })
    }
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
    let sites = SignInSites::new(&gateway, &login);
    let slot = Arc::clone(slot);
    login_window::open(
        app,
        format!("campus-login-{id}"),
        login,
        move |url| {
            if valid_callback(url, &gateway, kind) {
                Visit::Callback
            } else if sites.allows(url) {
                Visit::Allow
            } else {
                Visit::Deny
            }
        },
        move |callback| {
            reply(&slot, callback);
        },
    )
    .map_err(|_| error("无法打开 aTrust 登录窗口 / Could not open the aTrust login window"))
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

    fn allowed(gateway: &str, login: &str, target: &str) -> bool {
        let gateway = Url::parse(gateway).unwrap();
        let login = Url::parse(login).unwrap();
        SignInSites::new(&gateway, &login).allows(&Url::parse(target).unwrap())
    }

    #[test]
    fn sign_in_covers_fudan_sso_and_wechat_and_rejects_http_or_unknown() {
        for (url, expected) in [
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
            assert_eq!(
                allowed(
                    "https://vpn.fudan.edu.cn/",
                    "https://auth.example.test/login",
                    url
                ),
                expected,
                "{url}"
            );
        }
    }

    #[test]
    fn sign_in_covers_tongji_unified_identity_and_its_third_party_options() {
        for (url, expected) in [
            (
                "https://iam.tongji.edu.cn/idp/authcenter/ActionAuthChain",
                true,
            ),
            ("https://ids.tongji.edu.cn/", true),
            // 登录页提供 QQ、微信与企业微信入口
            ("https://graph.qq.com/oauth2.0/show?which=Login", true),
            ("https://xui.ptlogin2.qq.com/cgi-bin/xlogin", true),
            ("https://ssl.ptlogin2.graph.qq.com/check_sig", true),
            ("https://open.work.weixin.qq.com/wwopen/sso/qrConnect", true),
            ("https://open.weixin.qq.com/connect/qrconnect", true),
            ("https://qzone.qq.com/", false),
            ("https://ptlogin2.qq.com.example.org/", false),
            ("https://tongji.edu.cn.example.org/", false),
            ("https://uis.fudan.edu.cn/login", false),
            ("http://iam.tongji.edu.cn/idp/", false),
        ] {
            assert_eq!(
                allowed(
                    "https://vpn2.tongji.edu.cn/",
                    "https://iam.tongji.edu.cn/idp/oauth2/authorize",
                    url
                ),
                expected,
                "{url}"
            );
        }
    }

    #[test]
    fn a_public_suffix_is_never_treated_as_a_school() {
        assert!(!allowed(
            "https://edu.cn/",
            "https://login.example.co.uk/",
            "https://other.edu.cn/"
        ));
        assert!(allowed(
            "https://edu.cn/",
            "https://login.example.co.uk/",
            "https://sso.example.co.uk/"
        ));
        assert!(!allowed(
            "https://edu.cn/",
            "https://login.example.co.uk/",
            "https://other.co.uk/"
        ));
    }
}
