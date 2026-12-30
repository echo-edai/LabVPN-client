import { translate } from "@/locales";
import { EVENTS } from "./constants";
import { results } from "./nodes";
import type { AppConfig, NodeDelayEvent, SubscriptionNode, SubscriptionNodes } from "./types";

const events = new EventTarget();

export function mockListen<T>(name: string, handler: (payload: T) => void) {
  const receive = (event: Event) => handler((event as CustomEvent<T>).detail);
  events.addEventListener(name, receive);
  return () => events.removeEventListener(name, receive);
}

export function emitMock(name: string, detail: unknown) {
  events.dispatchEvent(new CustomEvent(name, { detail }));
}

export const query = new URLSearchParams(typeof location === "undefined" ? "" : location.search);
export const scene = query.get("scene") || "connected";
const regions = ["node.region.hk", "node.region.jp", "node.region.sg", "node.region.tw",
  "mock.usa", "node.region.kr", "node.region.de", "mock.sydney", "mock.gb"] as const;
const protocols = ["ss", "vmess", "trojan", "hysteria2"];
const cache = new Map<string, SubscriptionNode[]>();
let active: AbortController | null = null;
let warmup = scene === "testing";

export function mockNodes(config: AppConfig, running: boolean): SubscriptionNodes {
  const sub = config.subscription;
  const key = sub.activeId || sub.url;
  const lang = config.ui.language;
  const count = key ? sub.proxyCount ?? 0 : 0;
  let nodes = cache.get(key);
  if (!nodes || nodes.length !== count) {
    nodes = Array.from({ length: count }, (_, i): SubscriptionNode => ({
      name: translate(lang, regions[i % regions.length]) + " " + String(1 + Math.floor(i / regions.length)).padStart(2, "0"),
      protocol: protocols[i % protocols.length], status: "unknown", delay: null, testedAt: null,
    }));
    cache.set(key, nodes);
  }
  const automatic = config.nodeSelection.mode === "auto";
  const best = results(nodes).fastest ?? nodes[0];
  const selected = automatic ? running ? best?.name : null : config.nodeSelection.selected;
  const last = nodes.reduce((ts, n) => n.testedAt && n.testedAt > ts ? n.testedAt : ts, "");
  const snapshot: SubscriptionNodes = {
    subscriptionId: sub.activeId ?? null, nodes: [...nodes], mode: config.nodeSelection.mode,
    notices: !key ? [] : [translate(lang, "mock.traffic"), translate(lang, "mock.maintenance")],
    current: nodes.find((n) => n.name === selected)?.name ?? null,
    testing: Boolean(active), lastTestedAt: last || null,
  };
  if (warmup && key) {
    warmup = false;
    void mockTest(config, running);
    snapshot.testing = true;
  }
  return snapshot;
}

export function stopMockTest() {
  active?.abort();
  active = null;
}

export async function mockTest(config: AppConfig, running: boolean, names?: string[]) {
  if (active) throw new Error("test already running");
  const { subscriptionId, nodes } = mockNodes(config, running);
  const target = nodes.filter((node) => !names || names.includes(node.name));
  const controller = new AbortController();
  active = controller;
  const list = cache.get(subscriptionId || config.subscription.url)!;
  for (const [index, item] of target.entries()) {
    await new Promise((resolve) => setTimeout(resolve, names ? 720 : 100 + (index % 3) * 45));
    if (controller.signal.aborted) break;
    const i = nodes.indexOf(item);
    // 香港 03 保持可用，方便从故障场景走查切换到最快节点。
    const down = (scene === "node-down" && i === 0) || (i !== 18 && (i % 7 === 4 || i % 11 === 9));
    const node: SubscriptionNode = {
      ...item, status: down ? i % 2 ? "error" : "timeout" : "ok",
      delay: down ? null : i === 18 ? 46 : 68 + (i * 71) % 352,
      testedAt: new Date().toISOString(),
    };
    list[i] = node;
    emitMock(EVENTS.nodeDelay, { subscriptionId, node, done: index + 1, total: target.length } satisfies NodeDelayEvent);
  }
  if (controller === active) active = null;
  return mockNodes(config, running);
}
