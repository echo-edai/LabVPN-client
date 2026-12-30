import type { SubscriptionNode } from "./types";

export function validSubscriptionLink(link: string) {
  if (/^file:\/\/\/.+/i.test(link)) return true;
  if (!/^https?:\/\/[^/\s]+/i.test(link) || /\s/.test(link)) return false;
  try {
    return Boolean(new URL(link).hostname);
  } catch {
    return false;
  }
}

const regions = {
  hk: /香港|港岛|🇭🇰|hong[ -]?kong|(?:^|[^a-z])hk(?:g)?(?![a-z])/i,
  tw: /台湾|台灣|台北|臺灣|新北|🇹🇼|taiwan|taipei|(?:^|[^a-z])(?:tw|tpe)(?![a-z])/i,
  jp: /日本|东京|東京|大阪|🇯🇵|japan|tokyo|osaka|(?:^|[^a-z])(?:jp|nrt|kix)(?![a-z])/i,
  sg: /新加坡|狮城|獅城|🇸🇬|singapore|(?:^|[^a-z])(?:sg|sin)(?![a-z])/i,
  us: /美国|美國|洛杉矶|纽约|西雅图|硅谷|🇺🇸|united states|los angeles|new york|seattle|(?:^|[^a-z])(?:usa?|lax|sjc)(?![a-z])/i,
  kr: /韩国|韓國|首尔|首爾|🇰🇷|korea|seoul|(?:^|[^a-z])(?:kr|icn)(?![a-z])/i,
  gb: /英国|英國|伦敦|🇬🇧|london|united kingdom|(?:^|[^a-z])(?:uk|gb)(?![a-z])/i,
  de: /德国|德國|法兰克福|🇩🇪|germany|frankfurt|(?:^|[^a-z])de(?![a-z])/i,
  other: /./,
};

export type Region = keyof typeof regions;
export const regionKeys = Object.keys(regions) as Region[];
export type Filter = "all" | "ok" | "down";
export function regionOf(name: string): Region {
  return regionKeys.find((key) => regions[key].test(name)) ?? "other";
}

function measured(node: SubscriptionNode): node is SubscriptionNode & { delay: number } {
  return node.status === "ok" && node.delay !== null && Number.isFinite(node.delay) && node.delay >= 0;
}

export function speed(node: SubscriptionNode) {
  if (node.status === "timeout" || node.status === "error") return "down";
  if (node.status === "testing") return "testing";
  if (!measured(node)) return "unknown";
  return node.delay < 150 ? "fast" : node.delay < 300 ? "normal" : "slow";
}

function rank(node: SubscriptionNode) {
  return measured(node) ? node.delay : speed(node) === "down" ? Infinity : Number.MAX_VALUE;
}

export function listNodes(nodes: SubscriptionNode[], options: {
  current?: string | null;
  region?: Region | "all";
  filter?: Filter;
  search?: string;
  original?: boolean;
} = {}) {
  const needle = options.search?.trim().toLowerCase() ?? "";
  return nodes.filter((node) =>
    node.name.toLowerCase().includes(needle) &&
    (!options.region || options.region === "all" || regionOf(node.name) === options.region) &&
    (options.filter === "ok" ? measured(node) : options.filter !== "down" || speed(node) === "down"),
  ).sort((a, b) =>
    Number(b.name === options.current) - Number(a.name === options.current) ||
    (options.original ? 0 : rank(a) - rank(b)),
  );
}

export function results(nodes: SubscriptionNode[]) {
  const usable = listNodes(nodes, { filter: "ok" });
  return { count: usable.length, down: nodes.filter((node) => speed(node) === "down").length, fastest: usable[0] };
}

// 订阅里的名称用于区分线路，保留原始标识，链接只显示域名。
export function displayName(value: string, fallback: string) {
  return (value ?? "").trim().replace(/(?:https?|file):\/\/[^\s，。；"'<>]+/gi, (url) => {
    try {
      return new URL(url).hostname || "***";
    } catch {
      return "***";
    }
  }) || fallback;
}
