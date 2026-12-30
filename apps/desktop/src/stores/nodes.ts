import { create } from "zustand";
import { EVENTS } from "@/lib/constants";
import { api, onEvent } from "@/lib/ipc";
import { results } from "@/lib/nodes";
import { failureOf, missingCommand } from "@/lib/problems";
import type { AppConfig, NodeDelayEvent, SubscriptionNodes } from "@/lib/types";

const empty: SubscriptionNodes = {
  subscriptionId: null, nodes: [], notices: [], mode: "auto", current: null, testing: false, lastTestedAt: null,
};

interface NodeStore {
  data: SubscriptionNodes;
  loading: boolean;
  progress: { done: number; total: number } | null;
  error: string;
  legacy: boolean;
  choosing: boolean;
  checked: string | null;
  sync: (config: AppConfig, connected: boolean) => Promise<void>;
  test: (names?: string[]) => Promise<SubscriptionNodes | null>;
  cancel: () => Promise<void>;
  choose: (name: string | null) => Promise<boolean>;
  fastest: () => Promise<string | null>;
  invalidate: () => void;
  receive: (event: NodeDelayEvent) => void;
}

// 订阅和连接改变后，忽略先前的返回值。测速不占用连接的 busy。
let revision = 0;
let online = false;
let run = 0;
export const useNodes = create<NodeStore>((set, get) => ({
  data: empty, loading: false, progress: null, error: "", legacy: false, choosing: false, checked: null,

  invalidate: () => {
    ++revision;
    ++run;
    online = false;
    const { data } = get();
    set({ checked: null, progress: null, loading: false,
      data: { ...data, testing: false, nodes: data.nodes.map((node) =>
        node.status === "testing" ? { ...node, status: "unknown" } : node) } });
  },

  sync: async (config, connected) => {
    const ticket = ++revision;
    ++run;
    online = connected;
    set({ loading: true, error: "", checked: null, progress: null, legacy: false, data: empty });
    if (!config.subscription.url && !config.subscription.proxyCount) {
      set({ loading: false });
      return;
    }
    try {
      const data = await api.getSubscriptionNodes();
      if (ticket !== revision) return;
      if (!Array.isArray(data?.nodes)) throw new Error("Invalid node list");
      set({ data: { ...empty, ...data, notices: data.notices ?? [] }, loading: false });
      if (connected && data.current && !data.testing && data.nodes.some((n) => n.name === data.current)) {
        await get().test([data.current]);
      }
    } catch (error) {
      const raw = failureOf(error).raw;
      const names = await api.getNodeCandidates().catch(() => []);
      if (ticket !== revision) return;
      set({ loading: false, legacy: missingCommand(raw), error: raw, data: {
        ...empty, mode: config.nodeSelection.mode, current: config.nodeSelection.selected,
        subscriptionId: config.subscription.activeId ?? null,
        nodes: (Array.isArray(names) ? names : []).map((name) => ({
          name, protocol: "", delay: null, testedAt: null, status: "unknown",
        })),
      } });
    }
  },

  receive: ({ subscriptionId, node, done, total }) => {
    const { data } = get();
    if (!data.testing || data.subscriptionId !== subscriptionId || !node?.name) return;
    const nodes = data.nodes.map((n) => n.name === node.name ? node : n);
    set({ data: { ...data, nodes, testing: done < total, lastTestedAt: node.testedAt },
      checked: online && node.name === data.current ? node.name : get().checked,
      progress: done < total ? { done, total } : null });
  },

  test: async (names) => {
    const { data, legacy } = get();
    if (data.testing || !data.nodes.length || legacy) return null;
    const ticket = ++run;
    const total = names?.length ?? data.nodes.length;
    const nodes = data.nodes.map((n) => !names || names.includes(n.name) ? { ...n, status: "testing" as const } : n);
    set({ data: { ...data, nodes, testing: true }, progress: { done: 0, total }, error: "" });
    try {
      const result = await api.testSubscriptionNodes(names);
      if (ticket !== run) return null;
      if (result?.subscriptionId !== data.subscriptionId || !Array.isArray(result.nodes)) throw new Error("Invalid result");
      const verified = online && result.current && (!names || names.includes(result.current));
      set({ data: { ...result, notices: result.notices ?? [] }, progress: null, checked: verified ? result.current : get().checked });
      return result;
    } catch (error) {
      if (ticket !== run) return null;
      const raw = failureOf(error).raw;
      set({ data, progress: null, error: raw, legacy: missingCommand(raw) });
      return null;
    }
  },

  cancel: async () => {
    if (!get().data.testing) return;
    const ticket = ++run;
    try {
      await api.cancelNodeTest();
      const data = await api.getSubscriptionNodes();
      if (!Array.isArray(data?.nodes)) throw new Error("Invalid node list");
      if (ticket === run) set({ data: { ...data, notices: data.notices ?? [] }, progress: null });
    } catch (error) {
      if (ticket !== run) return;
      const data = get().data;
      set({ data: { ...data, testing: false, nodes: data.nodes.map((n) =>
        n.status === "testing" ? { ...n, status: "unknown" } : n) }, progress: null, error: failureOf(error).raw });
    }
  },

  choose: async (name) => {
    if (get().choosing || get().data.testing) return false;
    const ticket = revision;
    set({ choosing: true, error: "" });
    try {
      const result = name ? await api.selectNode(name) : await api.selectNodeAuto();
      if (!result.ok) throw result;
      if (ticket !== revision) return false;
      const data = await api.getSubscriptionNodes().catch(() => ({
        ...get().data, mode: name ? "manual" as const : "auto" as const, current: name,
      }));
      if (ticket !== revision) return false;
      if (!Array.isArray(data?.nodes)) throw new Error("Invalid node list");
      set({ data: { ...data, notices: data.notices ?? [] }, checked: null });
      if (online && data.current && !get().legacy) void get().test([data.current]);
      return true;
    } catch (error) {
      if (ticket === revision) set({ error: failureOf(error).raw, legacy: get().legacy || missingCommand(failureOf(error).raw) });
      return false;
    } finally {
      set({ choosing: false });
    }
  },

  fastest: async () => {
    const data = await get().test();
    return data ? results(data.nodes).fastest?.name ?? null : null;
  },
}));

export const listenForNodes = () => onEvent<NodeDelayEvent>(EVENTS.nodeDelay, useNodes.getState().receive);
