import type { EngineStatus, Language, VpnErrorKind, VpnStatus } from "./types";

const actions = {
  reuseUnavailable: "managed", portBusy: "ports", signIn: "account", cancelled: "connect",
  timeout: "restart", network: "restart", exited: "restart", unknown: "restart",
  incomplete: "account", cleanup: "disconnect", connection: "connect", unsupported: "settings",
  permission: "service", declined: "service", serviceVersion: "service", forward: "advanced",
  config: "settings", campusConfig: "campus", subscription: "nodes", lifecycle: "connect",
} as const;

export interface Failure {
  code?: string;
  raw: string;
  errorKind?: VpnErrorKind | null;
  second?: boolean;
  campus?: boolean;
  managed?: boolean;
}

export function redact(text: string) {
  return text.replace(/(?:https?|file):\/\/[^\s"'<>，。；]+/gi, "***")
    .replace(/((?:password|token|secret|passphrase|密码)\s*[:=]\s*)[^\s,;]+/gi, "$1***");
}

export function failureOf(error: unknown): Failure {
  const record = (error && typeof error === "object" ? error : {}) as Record<string, unknown>;
  const code = typeof record.code === "string" ? record.code : undefined;
  return { code, raw: redact([record.message ?? String(error), record.detail].filter(Boolean).join("\n")) };
}

export function campusFailure(vpn: VpnStatus | null, second = false): Failure | null {
  return vpn?.enabled && vpn.state === "error"
    ? { campus: true, second, managed: vpn.managed, errorKind: vpn.errorKind, raw: vpn.lastError || vpn.message || "" }
    : null;
}

// 优先展示明确的失败原因，同一故障不再叠加程序返回的笼统报错。
export function mainFailure(failure: Failure | null, engine: EngineStatus | null, vpn: VpnStatus | null,
  tongji: VpnStatus | null): Failure | null {
  const engineFailure = failure ?? (engine?.state === "error" || engine?.lastError ? { raw: engine?.lastError ?? "" } : null);
  if (!engine?.running && !engineFailure) return null;
  const school = campusFailure(vpn) ?? campusFailure(tongji, true);
  if (!engineFailure) return school;
  if (school && ["vpn", "vpnAuth", "reuseUnavailable"].includes(engineFailure.code ?? "")) return school;
  const kind = classify(engineFailure);
  // 旧的笼统错误码有时和学校返回的具体原因同时到达。
  if (school?.errorKind && school.errorKind !== "unknown" &&
    (kind === "timeout" || (engineFailure.code === "port_error" && kind === "portBusy"))) return school;
  return kind === "connection" ? school ?? engineFailure : engineFailure;
}

export function missingCommand(text: string) {
  return /(?:unknown|missing|not found|unsupported) command|command.*(?:not found|not registered|unknown)|未实现的命令/i.test(text);
}

// 旧版握手超时也可能使用 port_error，不能误导用户换端口。
function classify({ code, raw, errorKind, campus, managed }: Failure): keyof typeof actions {
  if (code === "incomplete") return "incomplete";
  if (code === "cleanup") return "cleanup";
  if (code === "lifecycle") return /取消|cancelled|canceled/i.test(raw) ? "cancelled" : "lifecycle";
  if (code === "port") return "portBusy";
  if (code === "vpnForward") return "forward";
  if (code === "helper_declined") return "declined";
  if (code === "helper_version") return "serviceVersion";
  if (code === "helper" || code === "tun_not_ready") return "permission";
  if (code === "subscription" || code === "yaml") return "subscription";
  if (code === "config") return /campus|tongji|fudan|vpn\.|校内|学校|校园|同济|复旦/i.test(raw) ? "campusConfig" : "config";
  if (["engine", "mihomo", "core", "io", "startup", "systemProxy", "secrets"].includes(code ?? "")) return "connection";
  if (errorKind && errorKind !== "unknown" && Object.hasOwn(actions, errorKind)) return errorKind;
  if (code === "reuseUnavailable") return "reuseUnavailable";
  if (/cleanup failed|清理失败|进程.*未退出/i.test(raw)) return "cleanup";
  if (missingCommand(raw)) return "unsupported";
  if (/取消|cancelled|canceled/i.test(raw) || code === "cancelled") return "cancelled";
  if (/复用|reuse|socks5|握手|handshake/i.test(raw) && managed === false) return "reuseUnavailable";
  if (/被占用|地址已在使用|address already in use|EADDRINUSE|port.*(?:busy|in use)/i.test(raw)) return "portBusy";
  if (/握手.*超时|handshake.*(?:timed out|timeout)/i.test(raw)) return "timeout";
  if (code === "port_error" || code === "port_busy") return "portBusy";
  if (/密码|登录失败|拒绝登录|session expired|signed out|credentials|rejected the login/i.test(raw)) return "signIn";
  if (campus || errorKind || code === "vpn" || code === "vpnAuth") {
    if (/超时|timeout|timed out/i.test(raw)) return "timeout";
    if (/无法连接|连不上|unreachable|no such host/i.test(raw)) return "network";
    return "unknown";
  }
  if (/helper|权限|管理员|permission/i.test(raw)) return "permission";
  return "connection";
}

export function translateFailure(failure: Failure) {
  const kind = classify(failure);
  const detail = kind !== "signIn" ? kind
    : /会话已过期|session expired/i.test(failure.raw) ? "expired"
    : /已被网关结束|在其他设备上登录|ended this VPN session|signed out/i.test(failure.raw) ? "elsewhere"
    : /locked or disabled|账号已锁定|no tunnel for this account|没有建立隧道/i.test(failure.raw) ? "restricted"
    : kind;
  return {
    kind,
    title: ("issue." + kind) as `issue.${typeof kind}`,
    body: ("reason." + detail) as `reason.${typeof detail}`,
    action: actions[kind],
    raw: redact(failure.raw),
    second: Boolean(failure.second),
  };
}

// 后端把影响使用的提示写成“中文 / English”，其余诊断只进日志。
export function connectionHints(engine: EngineStatus | null, language: Language) {
  if (!engine?.running) return [];
  const pairs = (engine.warnings ?? []).map((text) => text.split(" / ")).filter((pair) => pair.length === 2);
  return [...new Set(pairs.map(([zh, en]) => language === "zh-CN" ? zh : en))].slice(0, 3);
}
