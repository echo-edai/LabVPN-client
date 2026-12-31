/** 前后端同源常量（代理组名/路由/密钥键）。 */

import type { CampusVpnProtocol } from "@/lib/types";

export const APP_VERSION: string = typeof __APP_VERSION__ === "string" ? __APP_VERSION__ : "0.5.1";
export const DEFAULT_THEME_PRESET = "watermelon";

export const GROUP = {
  proxy: "🚀 代理",
  auto: "♻️ 自动选择",
  campus: "🎓 校内",
  tongji: "🎓 同济",
  tongjiVpn: "🏫 同济 VPN",
  ssh: "🐧 SSH 转发",
  adblock: "🛑 广告拦截",
  final: "🐟 漏网之鱼",
  fdu: "🏫 校内 VPN",
} as const;

export const ROUTES = {
  dashboard: "/",
  wizard: "/setup",
  analytics: "/analytics",
  setupSubscription: "/setup/subscription",
  setupCampus: "/setup/campus",
  setupSsh: "/setup/ssh",
  merge: "/merge",
  logs: "/logs",
  settings: "/settings",
} as const;

export type RoutePath = (typeof ROUTES)[keyof typeof ROUTES];

/** 密钥库键名（与 Rust 侧 secret_keys 保持一致）。 */
export const SECRET_KEYS = {
  campusPassword: "campus_vpn.password",
  campusTotp: "campus_vpn.totp_secret",
  sshPassword: "ssh.password",
  sshKeyPassphrase: "ssh.key_passphrase",
  controllerSecret: "engine.controller_secret",
} as const;

/** 事件名（与 Rust events.rs 保持一致）。 */
export const EVENTS = {
  engineStatus: "engine://status",
  configChanged: "config://changed",
  nodeDelay: "nodes://delay",
  vpnStatus: "vpn://status",
  tongjiStatus: "vpn://tongji",
  vpnAuth: "vpn://auth",
  vpnAuthDone: "vpn://auth-done",
  campusStatus: "campus://status",
  traffic: "traffic://update",
  proxySelected: "proxy://selected",
  trayConnected: "tray://connected",
  trayFailed: "tray://failed",
  navigateSettings: "navigate://settings",
} as const;

/** 登录密码的键。MotionPro 按网关分开保存，不会把密码发给另一所学校。 */
export function campusPasswordKey(campus: { protocol: CampusVpnProtocol; server: string }): string {
  return campus.protocol === "motionpro"
    ? `campus_vpn.motionpro:${campus.server.trim().toLowerCase()}`
    : SECRET_KEYS.campusPassword;
}

export function campusSessionKey(campus: {
  server: string;
  port: number;
  loginDomain: string;
}): string {
  return `campus_vpn.atrust:${campus.server.trim().toLowerCase()}:${campus.port}:${campus.loginDomain.trim()}`;
}

export const MAX_TRAFFIC_POINTS = 60;
