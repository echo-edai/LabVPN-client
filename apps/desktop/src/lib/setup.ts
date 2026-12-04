import type { AppConfig } from "./types";

/** 判断用户是否已经完成任意有效网络入口配置（与后端 has_configured_service 保持一致）。 */
export function isSetupComplete(config: AppConfig | null | undefined): boolean {
  if (!config) return false;
  if (config.ui.setupCompleted) return true;
  const subReady = Boolean(
    config.subscription.enabled && (config.subscription.url.trim().length > 0 || (config.subscription.proxyCount ?? 0) > 0),
  );
  const vpnReady = Boolean(
    config.campusVpn.enabled && (!config.campusVpn.managed || config.campusVpn.username.trim().length > 0),
  );
  const sshReady = Boolean(
    config.sshProxy.enabled && config.sshProxy.host.trim().length > 0 && config.sshProxy.username.trim().length > 0,
  );
  return subReady || vpnReady || sshReady;
}
