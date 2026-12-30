/** 格式化工具。 */
import { normalizeLanguage, translate } from "@/locales";
import type { Language, TrafficInfo } from "@/lib/types";

export function formatBytes(bytes: number, digits = 1): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  const index = clamp(Math.floor(Math.log(bytes) / Math.log(1024)), 0, units.length - 1);
  const value = bytes / 1024 ** index;
  return `${value.toFixed(index === 0 ? 0 : digits)} ${units[index]}`;
}

export function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function formatDuration(totalSeconds: number, language?: Language): string {
  if (!Number.isFinite(totalSeconds) || totalSeconds < 0) return "—";
  const h = Math.floor(totalSeconds / 3600);
  const m = Math.floor(totalSeconds / 60) % 60;
  const s = Math.floor(totalSeconds) % 60;
  return translate(normalizeLanguage(language), h ? "format.durationH" : m ? "format.durationM" : "format.durationS", { h, m, s });
}

export function formatPercent(ratio: number): string {
  if (!Number.isFinite(ratio)) return "—";
  return `${Math.round(Math.min(1, Math.max(0, ratio)) * 100)}%`;
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function trafficUsage(traffic: TrafficInfo | null, language?: Language, now = Date.now()) {
  const lang = normalizeLanguage(language);
  const valid = (n?: number) => n && Number.isFinite(n) && n > 0 ? n : 0;
  const used = valid(traffic?.upload) + valid(traffic?.download);
  const total = valid(traffic?.total);
  const left = Math.max(0, total - used);
  const days = traffic?.expire && valid(traffic.expire) ? (traffic.expire * 1000 - now) / 86_400_000 : null;
  return {
    used, total, left,
    ratio: total ? left / total : null,
    remaining: translate(lang, total ? "format.remaining" : traffic ? "format.used" : "format.unknown", {
      left: formatBytes(left), total: formatBytes(total), used: formatBytes(used),
    }),
    expireText: translate(lang, days === null ? "format.noExpiry" : days <= 0 ? "format.expired"
      : days < 1 ? "format.today" : days === 1 ? "format.tomorrow" : "format.expires", { days: Math.ceil(days ?? 0) }),
    expired: days !== null && days <= 0,
  };
}

export function relativeTime(input: string | null | undefined, language?: Language): string {
  const lang = normalizeLanguage(language);
  const time = Date.parse(input ?? "");
  if (!Number.isFinite(time)) return translate(lang, "format.never");
  const minutes = Math.floor((Date.now() - time) / 60_000);
  if (minutes < 1) return translate(lang, "format.now");
  if (minutes < 60) return translate(lang, "format.minutes", { n: minutes });
  if (minutes < 1440) return translate(lang, "format.hours", { n: Math.floor(minutes / 60) });
  if (minutes < 43200) return translate(lang, "format.days", { n: Math.floor(minutes / 1440) });
  return new Date(time).toLocaleDateString(lang);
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
  return ts?.match(/(?:T|^| )(\d{2}:\d{2}:\d{2})/)?.[1] ?? ts ?? "—";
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
