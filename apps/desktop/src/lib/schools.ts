import { gatewayOf, schoolOf } from "./campus";
import { campusPasswordKey, SECRET_KEYS } from "./constants";
import { mergeUniqueEntries, parseEntryList } from "./format";
import type { AppConfig, CampusVpnConfig, SecretUpdates } from "./types";

export type Choice = "fudan" | "tongji" | "both" | "none" | "other";
export const tongjiServer = gatewayOf("tongji", "motionpro");
export const tongjiKey = campusPasswordKey({ protocol: "motionpro", server: tongjiServer });

export function choiceOf(c: Pick<AppConfig, "campusVpn" | "tongjiVpn">): Choice {
  if (!c.campusVpn.enabled) return "none";
  return c.tongjiVpn.enabled ? "both" : schoolOf(c.campusVpn.server);
}

export function schoolDraft(config: AppConfig) {
  const { campusVpn: primary, tongjiVpn: second } = config;
  return {
    primary, second, password: "", password2: "", totp: "",
    extraDomains: mergeUniqueEntries(primary.customProxyDomains, config.routing.extraCampusDomains).join(", "),
    campusCidrs: primary.campusCidrs.join(", "), domains: second.domains.join(", "),
  };
}
export type SchoolDraft = ReturnType<typeof schoolDraft>;

// 双校的同济连接没有备用登录和转发字段，切换时不能静默丢掉。
export function requiresSingleSchool(primary: CampusVpnConfig) {
  return primary.managed && schoolOf(primary.server) === "tongji" &&
    (primary.protocol !== "motionpro" || primary.server.trim().toLowerCase() !== tongjiServer ||
      primary.port !== 443 || !!primary.portForwarding);
}

export function schoolNumberError(draft: SchoolDraft, config: AppConfig): "campus.checkNumber" | "campus.checkSettings" | null {
  const { primary, second } = draft;
  if (!primary.enabled) return null;
  const valid = (port: number) => Number.isInteger(port) && port > 0 && port <= 65535;
  const ports = [config.engine.controllerPort, config.engine.mixedPort, primary.socksPort];
  if (!valid(primary.socksPort) || (primary.managed && !valid(primary.port))) return "campus.checkNumber";
  if (second.enabled && (!valid(second.socksPort) || ports.includes(second.socksPort) ||
    Number(primary.portForwarding?.bindAddress.split(":").pop()) === second.socksPort)) return "campus.checkSettings";
  return null;
}

export function changeSchool(d: SchoolDraft, next: Choice, defaults: CampusVpnConfig, config: AppConfig) {
  const result = { ...d, password: "", password2: "", totp: "" };
  const old = schoolOf(d.primary.server);
  const fromTongji = old === "tongji";
  if (next === "none") {
    return { ...result, primary: { ...d.primary, enabled: false }, second: { ...d.second, enabled: false } };
  }
  let second = { ...d.second, enabled: next === "both" };
  const school = next === "both" ? "fudan" : next;
  let primary = { ...d.primary, enabled: true };
  if (fromTongji && school !== "tongji" && d.primary.protocol === "motionpro" && d.primary.server.trim().toLowerCase() === tongjiServer) {
    second = { ...second, username: primary.username, managed: primary.managed, socksPort: primary.socksPort,
      domains: parseEntryList(d.extraDomains) };
    result.domains = d.extraDomains;
  }
  if (school !== old) {
    // 学校之间不沿用登录域、探测目标、转发和凭据。
    primary = { ...defaults, enabled: true, managed: true, username: "", server: school === "other" ? "" : defaults.server };
    if (school === "tongji") {
      primary = { ...primary, server: tongjiServer, protocol: "motionpro", username: second.username,
        managed: second.managed, socksPort: second.socksPort, customProxyDomains: parseEntryList(d.domains) };
    }
    result.extraDomains = primary.customProxyDomains.join(", ");
    result.campusCidrs = primary.campusCidrs.join(", ");
  }
  const taken = [config.engine.controllerPort, config.engine.mixedPort];
  if (second.enabled && fromTongji) taken.push(second.socksPort);
  if (primary.managed && school !== old) {
    while (taken.includes(primary.socksPort)) primary.socksPort++;
  }
  if (second.enabled && !fromTongji && !d.second.enabled && second.managed) {
    while ([...taken, primary.socksPort].includes(second.socksPort)) second.socksPort++;
  }
  return { ...result, primary, second };
}

// 草稿打开期间后端可能调整连接参数，只写入用户实际改过的字段。
function mergeFields<T extends object>(base: T, edited: T, latest: T): T {
  const next = { ...latest };
  for (const key of Object.keys(edited) as (keyof T)[]) {
    if (JSON.stringify(edited[key]) !== JSON.stringify(base[key])) next[key] = edited[key];
  }
  return next;
}

export function campusUpdates(d: SchoolDraft, initial?: AppConfig) {
  const { primary, second } = d;
  const secrets: SecretUpdates = {};
  if (primary.enabled && primary.managed) {
    if (primary.protocol !== "atrust" && d.password.trim()) secrets[campusPasswordKey(primary)] = d.password;
    if (primary.protocol === "easyconnect" && d.totp.trim()) secrets[SECRET_KEYS.campusTotp] = d.totp.trim();
  }
  if (second.enabled && second.managed && d.password2.trim()) secrets[tongjiKey] = d.password2;
  const apply = (latest: AppConfig) => {
    const next = campusFields(d, latest, secrets);
    if (!initial) return next;
    const base = campusFields(schoolDraft(initial), initial, {});
    return {
      ...next,
      campusVpn: mergeFields(base.campusVpn, next.campusVpn, latest.campusVpn),
      tongjiVpn: mergeFields(base.tongjiVpn, next.tongjiVpn, latest.tongjiVpn),
      routing: mergeFields(base.routing, next.routing, latest.routing),
    };
  };
  return { secrets, apply };
}

function campusFields(d: SchoolDraft, latest: AppConfig, secrets: SecretUpdates): AppConfig {
  const { primary, second } = d;
  const domains = parseEntryList(d.extraDomains);
  return {
    ...latest,
    campusVpn: {
      ...primary, username: primary.username.trim(), loginDomain: primary.loginDomain.trim(), server: primary.server.trim(),
      totpSecretRef: secrets[SECRET_KEYS.campusTotp] ? SECRET_KEYS.campusTotp : primary.totpSecretRef,
      keepaliveHost: primary.keepaliveHost.trim() || "223.5.5.5", binaryPath: primary.protocol === "easyconnect" ? primary.binaryPath?.trim() || null : null,
      portForwarding: primary.portForwarding ? { ...primary.portForwarding,
        bindAddress: primary.portForwarding.bindAddress.trim(), remoteAddress: primary.portForwarding.remoteAddress.trim(),
      } : null,
      serverIpOverride: primary.serverIpOverride?.trim() || null, customProxyDomains: domains,
      campusCidrs: parseEntryList(d.campusCidrs), probeTargets: primary.probeTargets.filter((p) => p.host.trim()),
    },
    tongjiVpn: { ...second, username: second.username.trim(), domains: parseEntryList(d.domains) },
    routing: { ...latest.routing, extraCampusDomains: domains },
    ui: { ...latest.ui, setupCompleted: true },
  };
}
