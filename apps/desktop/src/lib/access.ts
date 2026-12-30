import { schoolOf } from "./campus";
import { APP_VERSION } from "./constants";
import type { AppConfig, CampusStatus, SystemInfo, VpnStatus } from "./types";
import { campusFailure } from "./problems";

export function campusRows(config: AppConfig, vpn: VpnStatus | null, tongji: VpnStatus | null,
  campus: CampusStatus | null, running: boolean) {
  const primary = config.campusVpn;
  if (!primary.enabled) return [];
  const name = schoolOf(primary.server);
  const first = name === "fudan" ? "setupCampus.schoolFudan" : name === "tongji" ? "setupCampus.schoolTongji" : "home.campus";
  const schools = [{ name: first, status: vpn, direct: campus?.onCampus && primary.skipWhenOnCampus },
    { name: "setupCampus.schoolTongji", status: tongji, direct: false }] as const;
  return schools.slice(0, config.tongjiVpn.enabled ? 2 : 1).map(({ name, status, direct }, i) => {
    const failure = running ? campusFailure(status, i === 1) : null;
    const active = status?.state === "running" || status?.state === "reusing";
    const text = failure ? "status.error" : direct ? "campus.on" : !running ? "campus.stopped"
      : active ? "campus.working" : status?.state === "starting" ? "campus.wait" : "campus.unverified";
    return { name, text, failure, good: Boolean(!failure && (direct || (active && running))) } as const;
  });
}

export function hasSubscription(config: AppConfig) {
  const sub = config.subscription;
  return Boolean(sub.enabled && (sub.url?.trim() || sub.proxyCount));
}

export function hasAccess(config: AppConfig) {
  return hasSubscription(config) || config.campusVpn.enabled || Boolean(config.sshProxy.enabled && config.sshProxy.host);
}

// 旧版后台服务仍能使用，更新后才有新版的清理能力。
export function serviceOutdated(system: SystemInfo | null) {
  const plain = (version?: string | null) => version?.trim().replace(/^v/i, "") ?? "";
  return Boolean(system?.helperInstalled && plain(system.helperVersion) &&
    plain(system.helperVersion) !== plain(system.appVersion ?? APP_VERSION));
}

// 装过却没有回应：更新没成功、被系统停用，或文件被清理。Windows 按需启动，不算。
export function serviceStopped(system: SystemInfo | null) {
  return Boolean(system && system.os !== "windows" && system.helperInstalled && !system.helperRunning);
}
