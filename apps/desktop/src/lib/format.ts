/** 格式化工具。 */
import { normalizeLanguage } from "@/locales";
import type { Language } from "@/lib/types";

export function formatBytes(bytes: number, digits = 1): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** index;
  return `${value.toFixed(index === 0 ? 0 : digits)} ${units[index]}`;
}

export function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function formatDuration(totalSeconds: number, language?: Language): string {
  if (!Number.isFinite(totalSeconds) || totalSeconds < 0) return "—";
  const isEn = normalizeLanguage(language) === "en-US";
  const seconds = Math.floor(totalSeconds % 60);
  const minutes = Math.floor((totalSeconds / 60) % 60);
  const hours = Math.floor(totalSeconds / 3600);
  if (isEn) {
    if (hours > 0) return `${hours}h ${minutes}m`;
    if (minutes > 0) return `${minutes}m ${seconds}s`;
    return `${seconds}s`;
  }
  if (hours > 0) return `${hours} 小时 ${minutes} 分`;
  if (minutes > 0) return `${minutes} 分 ${seconds} 秒`;
  return `${seconds} 秒`;
}

export function formatPercent(ratio: number): string {
  if (!Number.isFinite(ratio)) return "—";
  return `${Math.round(Math.min(1, Math.max(0, ratio)) * 100)}%`;
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export interface TrafficUsage {
  used: number;
  total: number;
  ratio: number;
  expireText: string;
}

export function trafficUsage(
  traffic: { upload: number; download: number; total: number; expire: number | null } | null,
  language?: Language,
): TrafficUsage | null {
  if (!traffic) return null;
  const isEn = normalizeLanguage(language) === "en-US";
  const used = traffic.upload + traffic.download;
  const ratio = traffic.total > 0 ? used / traffic.total : 0;
  let expireText = isEn ? "No expiration" : "长期有效";
  if (traffic.expire) {
    const expireDate = new Date(traffic.expire * 1000);
    const days = Math.ceil((expireDate.getTime() - Date.now()) / 86_400_000);
    expireText = isEn
      ? days > 0
        ? `${expireDate.toLocaleDateString()} · ${days}d left`
        : `${expireDate.toLocaleDateString()} · Expired`
      : days > 0
        ? `${expireDate.toLocaleDateString()} · 剩余 ${days} 天`
        : `${expireDate.toLocaleDateString()} · 已过期`;
  }
  return { used, total: traffic.total, ratio, expireText };
}

export function relativeTime(input: string | null | undefined, language?: Language): string {
  const isEn = normalizeLanguage(language) === "en-US";
  if (!input) return isEn ? "Never" : "从未";
  const time = new Date(input).getTime();
  if (Number.isNaN(time)) return input;
  const diff = Date.now() - time;
  const minutes = Math.round(diff / 60_000);
  if (minutes < 1) return isEn ? "Just now" : "刚刚";
  if (minutes < 60) return isEn ? `${minutes}m ago` : `${minutes} 分钟前`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return isEn ? `${hours}h ago` : `${hours} 小时前`;
  const days = Math.round(hours / 24);
  if (days < 30) return isEn ? `${days}d ago` : `${days} 天前`;
  return new Date(time).toLocaleDateString();
}

const SUBSCRIPTION_FORMAT_EN: Record<string, string> = {
  "Clash / mihomo 配置": "Clash / mihomo YAML",
  "Base64 分享链接": "Base64 share links",
  "分享链接": "Share links",
  "未知格式": "Unknown format",
};

/** Localize backend subscription format label based on active UI language. */
export function subscriptionFormatLabel(
  raw: string | null | undefined,
  language?: Language,
): string {
  const trimmed = raw?.trim() ?? "";
  if (!trimmed) return "—";
  if (normalizeLanguage(language) === "en-US") {
    return SUBSCRIPTION_FORMAT_EN[trimmed] ?? trimmed;
  }
  return trimmed;
}

export function formatClock(ts: string): string {
  return ts.length > 8 ? ts.slice(-8) : ts;
}

export function truncateMiddle(input: string, max = 42): string {
  if (input.length <= max) return input;
  const half = Math.floor((max - 1) / 2);
  return `${input.slice(0, half)}…${input.slice(-half)}`;
}

export function newId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

/** 合并并去重域名/网段列表（保持首次出现顺序）。 */
export function mergeUniqueEntries(primary: string[], secondary: string[]): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of [...primary, ...secondary]) {
    const item = raw.trim();
    if (!item || seen.has(item)) continue;
    seen.add(item);
    result.push(item);
  }
  return result;
}

/** 解析逗号或换行分隔的文本为去重后的非空条目列表。 */
export function parseEntryList(raw: string): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const part of raw.split(/[\n,]/)) {
    const item = part.trim();
    if (!item || seen.has(item)) continue;
    seen.add(item);
    result.push(item);
  }
  return result;
}
