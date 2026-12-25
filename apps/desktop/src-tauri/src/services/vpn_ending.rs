//! 连接程序报告的登录失败与会话结束：识别原因，给出能照着处理的说明。

use std::sync::{Mutex, MutexGuard};

use labvpn_core::config::CampusVpnProtocol;

use super::vpn::redact_sensitive_vpn_line;

/// 登录失败或会话结束的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ending {
    /// 给用户看的说明
    pub message: String,
    /// 之后如何处理
    pub next: NextStep,
}

/// 结束之后能否自动重新登录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NextStep {
    /// 可以重试
    Retry,
    /// 缓存的登录状态已经失效，清除后重新登录
    DiscardSession,
    /// 再次提交账号密码可能锁定账号，或把另一台设备踢下线，等用户处理
    WaitForUser,
}

/// 登录阶段失败时的行首。
const SETUP_ERROR: &str = "VPN client setup error:";
/// 网关主动结束 MotionPro 会话时的行首。
const SESSION_ENDED: &str = "VPN session ended:";

/// 识别使登录或会话终止的输出，其他输出返回 `None`。`line` 不含行内时间。
pub(super) fn recognize(protocol: CampusVpnProtocol, line: &str) -> Option<Ending> {
    match protocol {
        CampusVpnProtocol::EasyConnect => None,
        CampusVpnProtocol::ATrust => recognize_atrust(line),
        CampusVpnProtocol::MotionPro => {
            let (detail, established) = match line.strip_prefix(SESSION_ENDED) {
                Some(detail) => (detail, true),
                None => (line.strip_prefix(SETUP_ERROR)?, false),
            };
            Some(motionpro_ending(detail, established))
        }
    }
}

fn recognize_atrust(line: &str) -> Option<Ending> {
    if line.contains("aTrust session expired") || line.contains("aTrust session maintenance failed")
    {
        return Some(Ending {
            message:
                "aTrust 登录会话已过期，请重新连接登录 / aTrust session expired, please reconnect"
                    .into(),
            next: NextStep::DiscardSession,
        });
    }
    let detail = line.strip_prefix(SETUP_ERROR)?;
    Some(Ending {
        message: format_atrust_setup_error(detail),
        next: NextStep::Retry,
    })
}

/// `established`：登录后被网关结束，而不是登录阶段失败。
fn motionpro_ending(detail: &str, established: bool) -> Ending {
    const UNREACHABLE: &[&str] = &[
        "dial ",
        "timeout",
        "deadline exceeded",
        "no such host",
        "connection refused",
        "unreachable",
        "reset by peer",
        "eof",
    ];
    let detail = redact_sensitive_vpn_line(detail.trim());
    let lower = detail.to_ascii_lowercase();
    let (summary, next) = if lower.contains("no tunnel for this account") {
        (NO_TUNNEL, NextStep::WaitForUser)
    } else if lower.contains("rejected the login") {
        (REJECTED, NextStep::WaitForUser)
    } else if established {
        (SIGNED_OUT, NextStep::WaitForUser)
    } else if lower.contains("refused the tunnel") || lower.contains("did not assign an address") {
        (NO_TUNNEL, NextStep::Retry)
    } else if lower.contains("no motionpro login page") {
        (NO_LOGIN_PAGE, NextStep::Retry)
    } else if lower.contains("x509:") {
        (UNTRUSTED, NextStep::Retry)
    } else if lower.contains("gateway is unavailable") {
        (UNAVAILABLE, NextStep::Retry)
    } else if UNREACHABLE.iter().any(|marker| lower.contains(marker)) {
        (UNREACHABLE_GATEWAY, NextStep::Retry)
    } else {
        (
            "MotionPro 登录失败 / MotionPro sign-in failed",
            NextStep::Retry,
        )
    };
    Ending {
        message: format!("{summary}: {detail}"),
        next,
    }
}

const REJECTED: &str = "VPN 网关没有接受这组账号密码，请核对统一身份认证的账号和密码。连续输错可能锁定账号，因此不会自动重试；如果官方客户端登录时还要短信验证码，目前暂不支持 / The VPN gateway did not accept this username and password. Check your unified identity account. Repeated failures can lock it, so LabVPN will not retry on its own. SMS codes are not supported yet";
const NO_TUNNEL: &str = "已通过登录，但网关没有建立隧道；请确认账号已开通 VPN，且没有在其他设备上使用 / Signed in, but the gateway did not open a tunnel. Check that the account has VPN access and is not in use on another device";
const SIGNED_OUT: &str = "VPN 会话已被网关结束，账号可能在其他设备上登录。为避免互相顶下线，不会自动重连，需要时请手动连接 / The gateway ended this VPN session; the account may be in use on another device. LabVPN will not reconnect on its own. Connect again when you need it";
const NO_LOGIN_PAGE: &str = "这个服务器没有 MotionPro 登录页，请检查服务器地址；同济大学使用 vpn.tongji.cn / This server has no MotionPro login page. Check the address; Tongji uses vpn.tongji.cn";
const UNTRUSTED: &str = "VPN 网关证书校验失败，已停止登录，密码没有发出 / The gateway certificate could not be verified, so the password was not sent";
const UNAVAILABLE: &str =
    "VPN 网关暂时不可用，请稍后再试 / The VPN gateway is temporarily unavailable. Try again later";
const UNREACHABLE_GATEWAY: &str = "无法连接 VPN 网关。请检查网络；学校的 VPN 通常只在校外可用 / Could not reach the VPN gateway. Check the network; campus VPNs usually work off campus only";

fn format_atrust_setup_error(detail: &str) -> String {
    let sanitized = redact_sensitive_vpn_line(detail.trim());
    let lower = sanitized.to_ascii_lowercase();
    if lower.contains("gateway rejected the login") {
        format!("aTrust 网关拒绝了这次登录，请重新连接；多次出现时请向学校确认账号的 VPN 权限 / aTrust gateway rejected this sign-in. Reconnect, or check your VPN access with your school if it keeps happening: {sanitized}")
    } else if lower.contains("x509:") {
        format!(
            "aTrust 网关或节点证书校验失败 / aTrust certificate verification failed: {sanitized}"
        )
    } else if lower.contains("no supported browser authentication method") {
        format!("网关未提供支持的浏览器登录方式 / No supported browser login method: {sanitized}")
    } else if lower.contains("complete trusted device challenge")
        || lower.contains("bindauthdevice")
        || lower.contains("trusted device")
    {
        format!("aTrust 授信终端校验失败 / aTrust trusted device verification failed: {sanitized}")
    } else if lower.contains("unsupported image challenge") || lower.contains("captcha") {
        format!("aTrust 网关要求图片验证码，暂不支持桌面端直接处理 / Gateway requires unsupported captcha: {sanitized}")
    } else if lower.contains("campus") || lower.contains("intranet") {
        format!("aTrust 可能位于校园网内或被网关策略拒绝 / Blocked by campus network or gateway policy: {sanitized}")
    } else if lower.contains("timeout")
        || lower.contains("connection refused")
        || lower.contains("dial ")
    {
        format!("aTrust 网关连接失败 / Could not reach the aTrust gateway: {sanitized}")
    } else if lower.contains("errsessioninvalid")
        || lower.contains("session")
        || lower.contains("10000004")
        || lower.contains("75500002")
        || lower.contains("401")
        || lower.contains("403")
    {
        format!(
            "aTrust 会话无效或需要重新登录 / aTrust session invalid, please reconnect: {sanitized}"
        )
    } else {
        format!("aTrust 登录或隧道建立失败 / aTrust setup failed: {sanitized}")
    }
}

/// 记住需要用户处理的登录，自动流程不再提交同一组账号密码。
#[derive(Default)]
pub(super) struct SignInHold(Mutex<Option<(u64, String)>>);

impl SignInHold {
    /// 记录这组账号密码不能自动重试的原因。
    pub fn set(&self, account: u64, reason: String) {
        *self.slot() = Some((account, reason));
    }

    /// 这组账号密码不能自动提交时返回原因。
    pub fn reason(&self, account: u64) -> Option<String> {
        self.slot()
            .as_ref()
            .filter(|(held, _)| *held == account)
            .map(|(_, reason)| reason.clone())
    }

    /// 用户主动连接或登录成功后解除。
    pub fn clear(&self) {
        *self.slot() = None;
    }

    fn slot(&self) -> MutexGuard<'_, Option<(u64, String)>> {
        self.0.lock().unwrap_or_else(|err| err.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CampusVpnProtocol::{ATrust, EasyConnect, MotionPro};

    fn ending(protocol: CampusVpnProtocol, line: &str) -> Ending {
        recognize(protocol, line).unwrap_or_else(|| panic!("not recognized: {line}"))
    }

    #[test]
    fn motionpro_failures_say_what_to_do_next() {
        for (line, zh, en, next) in [
            (
                "VPN client setup error: gateway rejected the login (status 301, /prx/000/http/localhost/login)",
                "核对统一身份认证的账号和密码",
                "did not accept this username and password",
                NextStep::WaitForUser,
            ),
            (
                "VPN client setup error: gateway rejected the login: no tunnel for this account",
                "确认账号已开通 VPN",
                "did not open a tunnel",
                NextStep::WaitForUser,
            ),
            (
                "VPN session ended: signed out by the gateway, the account may be in use on another device",
                "其他设备",
                "another device",
                NextStep::WaitForUser,
            ),
            (
                "VPN session ended: gateway rejected the login (status 200, /prx/000/http/localhost/login)",
                "核对统一身份认证的账号和密码",
                "did not accept this username and password",
                NextStep::WaitForUser,
            ),
            (
                "VPN client setup error: gateway refused the tunnel: status 403",
                "确认账号已开通 VPN",
                "did not open a tunnel",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: server has no MotionPro login page (status 404)",
                "vpn.tongji.cn",
                "no MotionPro login page",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: gateway is unavailable (status 503)",
                "稍后再试",
                "Try again later",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: tls: failed to verify certificate: x509: certificate is valid for *.tongji.edu.cn, not vpn.tongji.cn",
                "密码没有发出",
                "password was not sent",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: dial tcp 202.120.189.34:443: i/o timeout",
                "校外",
                "off campus",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: lookup vpn.tongji.cn on 223.5.5.5:53: no such host",
                "校外",
                "off campus",
                NextStep::Retry,
            ),
            (
                "VPN client setup error: read tunnel settings: unexpected end of JSON input",
                "MotionPro 登录失败",
                "MotionPro sign-in failed",
                NextStep::Retry,
            ),
        ] {
            let ending = ending(MotionPro, line);
            assert!(ending.message.contains(zh), "{line}\n{}", ending.message);
            assert!(ending.message.contains(en), "{line}\n{}", ending.message);
            assert_eq!(ending.next, next, "{line}");
            // 保留原始原因，便于对照日志排查。
            let detail = line.split_once(": ").unwrap().1;
            assert!(ending.message.ends_with(detail), "{}", ending.message);
        }
    }

    #[test]
    fn ordinary_output_is_not_an_ending() {
        for line in [
            "MotionPro tunnel lost, reconnecting: EOF",
            "MotionPro reconnect failed, next attempt in 1s: dial tcp: i/o timeout",
            "MotionPro gateway 202.120.189.175:443 is not usable: x509: certificate is valid for *.tongji.edu.cn",
            "SOCKS5 server listening on 127.0.0.1:11080",
        ] {
            assert_eq!(recognize(MotionPro, line), None, "{line}");
        }
        assert_eq!(recognize(ATrust, "aTrust TCP tunnel zero-RTT: true"), None);
        assert_eq!(
            recognize(EasyConnect, "VPN client setup error: login failed"),
            None
        );
    }

    #[test]
    fn an_expired_atrust_session_is_discarded() {
        for line in [
            "aTrust session expired: aTrust session is invalid; reauthentication required",
            "aTrust session maintenance failed: 401",
        ] {
            let ending = ending(ATrust, line);
            assert!(ending.message.starts_with("aTrust 登录会话已过期"));
            assert_eq!(ending.next, NextStep::DiscardSession);
        }
    }

    #[test]
    fn a_rejected_atrust_login_is_explained_instead_of_reported_as_missing_data() {
        // 同济网关拒绝授权码时的真实响应，旧版只显示「data not found」。
        let ending = ending(
            ATrust,
            "VPN client setup error: gateway rejected the login: code=75500005 message=The username or password is incorrect",
        );
        let message = ending.message;
        assert!(message.starts_with("aTrust "), "{message}");
        assert!(message.contains("网关拒绝"), "{message}");
        assert!(message.contains("rejected"), "{message}");
        assert!(message.contains("75500005"), "{message}");
        assert!(!message.contains("会话无效"), "{message}");
        assert_eq!(ending.next, NextStep::Retry);
    }

    #[test]
    fn a_held_sign_in_only_affects_the_same_account() {
        let hold = SignInHold::default();
        assert_eq!(hold.reason(1), None);
        hold.set(1, "rejected".into());
        assert_eq!(hold.reason(1).as_deref(), Some("rejected"));
        assert_eq!(hold.reason(2), None);
        hold.clear();
        assert_eq!(hold.reason(1), None);
    }
}
