/** 全局状态（Zustand）：快照、事件订阅、动作与提示。 */
import { create } from "zustand";

import { DEFAULT_THEME_PRESET, EVENTS, MAX_TRAFFIC_POINTS } from "@/lib/constants";
import { newId } from "@/lib/format";
import { api, IpcError, isTauri, onEvent } from "@/lib/ipc";
import { useNodes } from "./nodes";
import { failureOf, translateFailure, type Failure } from "@/lib/problems";
import { normalizeLanguage, translate, wireLanguage, type CanonicalLanguage, type MessageKey } from "@/locales";
import type {
  AiExposureData,
  AnalyticsData,
  AppConfig,
  AppSnapshot,
  CampusStatus,
  ConfigEnvelope,
  ConnectOutcome,
  CoreInfo,
  DiagnosticsResult,
  EngineStatus,
  ExistingVpn,
  Language,
  LogEntry,
  PresetInfo,
  PreviewResult,
  ProxyGroupInfo,
  RuleValidation,
  SecretUpdates,
  SshTestResult,
  SubscriptionInfo,
  SystemInfo,
  ThemeMode,
  ThemePreset,
  TrafficPoint,
  UpdateInfo,
  VpnStatus,
  VpnTestResult,
} from "@/lib/types";

export interface ToastItem {
  id: string;
  kind: "success" | "error" | "info" | "warn";
  title: string;
  message?: string;
}

type ResolvedTheme = "dark" | "light";

function resolveTheme(mode: ThemeMode): ResolvedTheme {
  if (mode === "system") {
    if (typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches) {
      return "dark";
    }
    return "light";
  }
  return mode;
}

function applyThemeClass(theme: ResolvedTheme, preset: ThemePreset) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.classList.toggle("dark", theme === "dark");
  root.classList.toggle("light", theme === "light");
  root.dataset.themePreset = preset;
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) {
    meta.setAttribute("content", getComputedStyle(root).getPropertyValue("--bg").trim());
  }
}

function withWireConfig(config: AppConfig): AppConfig {
  return {
    ...config,
    ui: {
      ...config.ui,
      language: wireLanguage(config.ui.language),
    },
  };
}

function runtimeFingerprint(config: AppConfig | null | undefined): string | null {
  if (!config) return null;
  const { ui: _ui, update: _update, nodeSelection, subscription, ...network } = config;
  const { mode: _mode, selected: _selected, ...testing } = nodeSelection;
  const { profiles: _profiles, lastUpdated: _date, traffic: _traffic, proxyCount: _count, ...source } = subscription;
  const rest = { network, testing, source };
  return JSON.stringify(rest);
}

export interface AppStore {
  failure: Failure | null;
  initError: string;
  permission: boolean;
  requestConnection: () => void;
  authorize: (choice: "install" | "browser" | "windows" | "cancel") => Promise<void>;
  repair: (failure?: Failure | null) => Promise<void>;
  ready: boolean;
  loading: boolean;
  busy: string | null;
  snapshot: AppSnapshot | null;
  config: AppConfig | null;
  envelope: ConfigEnvelope | null;
  engine: EngineStatus | null;
  vpn: VpnStatus | null;
  tongji: VpnStatus | null;
  campus: CampusStatus | null;
  subscription: SubscriptionInfo | null;
  system: SystemInfo | null;
  refreshSystemInfo: () => Promise<void>;
  core: CoreInfo | null;
  presets: PresetInfo[];
  logs: LogEntry[];
  proxyGroups: ProxyGroupInfo[];
  nodeCandidates: string[];
  analytics: AnalyticsData | null;
  aiExposure: AiExposureData | null;
  analyticsRange: "24h" | "7d" | "30d";
  traffic: TrafficPoint[];
  themeMode: ThemeMode;
  themePreset: ThemePreset;
  resolvedTheme: ResolvedTheme;
  language: CanonicalLanguage;
  toasts: ToastItem[];
  preview: PreviewResult | null;
  update: UpdateInfo | null;
  updateChecking: boolean;
  updateDownloading: boolean;
  updateDialogOpen: boolean;
  saving: boolean;
  lastSavedAt: number | null;
  appliedRuntimeFingerprint: string | null;
  needsApply: boolean;

  init: () => Promise<void>;
  t: (key: MessageKey, vars?: Record<string, string | number>) => string;
  refresh: () => Promise<void>;
  checkUpdate: (force?: boolean) => Promise<UpdateInfo | null>;
  downloadUpdate: () => Promise<boolean>;
  skipUpdate: (version: string) => Promise<void>;
  openUpdateDialog: () => void;
  closeUpdateDialog: () => void;
  loadProxyGroups: () => Promise<void>;
  saveConfig: (
    config: AppConfig,
    secrets?: SecretUpdates,
    options?: { silent?: boolean },
  ) => Promise<boolean>;
  patchConfig: (
    updater: (current: AppConfig) => AppConfig,
    options?: { silent?: boolean; secrets?: SecretUpdates },
  ) => Promise<boolean>;
  importConfig: (json: string, secrets?: SecretUpdates) => Promise<boolean>;
  applyConfig: () => Promise<boolean>;
  connect: () => Promise<boolean>;
  disconnect: () => Promise<void>;
  restart: () => Promise<void>;
  refreshCampus: () => Promise<void>;
  setCampusOverride: (value: boolean | null) => Promise<void>;
  importSubscription: (url: string, name?: string, onError?: (detail: string) => void) => Promise<boolean>;
  addSubscription: (url: string, name?: string, onError?: (detail: string) => void) => Promise<boolean>;
  selectSubscription: (id: string) => Promise<boolean>;
  deleteSubscription: (id: string) => Promise<boolean>;
  testSubscription: (url: string, onError?: (detail: string) => void) => Promise<SubscriptionInfo | null>;
  refreshSubscription: () => Promise<void>;
  testVpn: (tongji?: boolean) => Promise<VpnTestResult | null>;
  clearVpnSession: () => Promise<boolean>;
  testSsh: (host: string, port: number) => Promise<SshTestResult | null>;
  selectProxy: (group: string, name: string) => Promise<void>;
  loadNodeCandidates: () => Promise<void>;
  chooseNode: (name: string | null) => Promise<boolean>;
  loadAnalytics: (range?: "24h" | "7d" | "30d") => Promise<void>;
  loadAiExposure: (range?: "24h" | "7d" | "30d") => Promise<void>;
  updateAiDomains: (domains: string[]) => Promise<boolean>;
  testProxyDelay: () => Promise<void>;
  detectVpnBinary: () => Promise<ExistingVpn | null>;
  installHelper: () => Promise<void>;
  uninstallHelper: () => Promise<void>;
  startHelperElevated: () => Promise<void>;
  setSystemProxy: (enabled: boolean) => Promise<void>;
  setAutostart: (enabled: boolean) => Promise<void>;
  setThemeMode: (mode: ThemeMode) => void;
  setThemePreset: (preset: ThemePreset) => void;
  setLanguage: (language: Language) => void;
  pushToast: (kind: ToastItem["kind"], title: string, message?: string) => void;
  dismissToast: (id: string) => void;
  loadLogs: (limit?: number) => Promise<void>;
  clearLogs: () => Promise<void>;
  loadPreview: () => Promise<void>;
  diagnose: (input: string) => Promise<DiagnosticsResult | null>;
  validateRules: (rules: string[]) => Promise<RuleValidation | null>;
  exportDiagnostics: () => Promise<void>;
  openPath: (target: string) => Promise<void>;
  exportConfig: () => Promise<string | null>;
  resetConfig: () => Promise<boolean>;
}

// Windows 每次重新连接都会请求系统授权，只在第一次先解释。
const EXPLAINED = "labvpn.permissionExplained";
function permissionExplained() {
  try { return localStorage.getItem(EXPLAINED) === "true"; } catch { return false; }
}

let operation = 0;
let initialized = false;
let initInFlight = false;
let listenersRegistered = false;
let mockTrafficTimer: ReturnType<typeof setInterval> | null = null;
let saveQueue: Promise<unknown> = Promise.resolve();
let pendingRead: Promise<void> | null = null;

// 写入和读回共用一条队列。开始读取前到达的多次通知只读一次。
function syncConfig(get: () => AppStore, set: (patch: Partial<AppStore>) => void) {
  if (pendingRead) return pendingRead;
  const read = async () => {
    pendingRead = null;
    const envelope = await api.getConfig().catch(() => null);
    if (envelope?.config) set(envelopePatch(envelope, get().language));
  };
  pendingRead = saveQueue.then(read, read).catch(() => undefined);
  saveQueue = pendingRead;
  return pendingRead;
}

type Translator = (key: MessageKey, vars?: Record<string, string | number>) => string;

function makeTranslator(language: Language): Translator {
  return (key, vars) => translate(language, key, vars);
}

function messageOf(error: unknown): string {
  if (error instanceof IpcError) {
    return error.detail ? `${error.message}：${error.detail}` : error.message;
  }
  if (error instanceof Error) return error.message;
  return String(error);
}

// 旧版没有双校、更新或测速偏好时，保留原配置并补齐界面读取的字段。
function normalizeEnvelope(envelope: ConfigEnvelope) {
  const config = envelope.config;
  config.subscription.url ??= "";
  config.campusVpn.probeTargets ??= [];
  config.campusVpn.customProxyDomains ??= [];
  config.campusVpn.campusCidrs ??= [];
  config.campusVpn.loginDomain ??= "";
  config.campusVpn.keepaliveHost ??= "";
  config.campusVpn.username ??= "";
  config.campusVpn.server ??= "";
  config.routing.extraCampusDomains ??= [];
  config.routing.customRules ??= [];
  config.sshProxy.routes ??= [];
  config.sshProxy.host ??= "";
  config.sshProxy.username ??= "";
  config.tongjiVpn ??= { enabled: false, managed: true, username: "", socksPort: 11081, domains: [] };
  config.update ??= { autoCheck: false, skippedVersion: null };
  config.nodeSelection ??= { mode: "auto", selected: null, testUrl: "", intervalSeconds: 300, toleranceMs: 50 };
  config.tongjiVpn.domains ??= [];
  config.tongjiVpn.username ??= "";
  envelope.fudanDefaults ??= { ...config.campusVpn, protocol: "atrust", server: "vpn.fudan.edu.cn",
    username: "", managed: true, port: 443, binaryPath: null, loginDomain: "", portForwarding: null,
    serverIpOverride: null, customProxyDomains: [], extraArgs: [], totpSecretRef: null };
  return envelope;
}

function normalizeSnapshot(snapshot: AppSnapshot) {
  normalizeEnvelope(snapshot.config);
  if (snapshot.campus) snapshot.campus.signals ??= [];
  return snapshot;
}

function envelopePatch(envelope: ConfigEnvelope, prevLanguage: CanonicalLanguage) {
  normalizeEnvelope(envelope);
  const themeMode = envelope.config.ui.theme;
  const themePreset = envelope.config.ui.themePreset ?? DEFAULT_THEME_PRESET;
  const language = normalizeLanguage(envelope.config.ui.language);
  const resolvedTheme = resolveTheme(themeMode);
  applyThemeClass(resolvedTheme, themePreset);
  const normalizedConfig: AppConfig = {
    ...envelope.config,
    ui: { ...envelope.config.ui, language, themePreset },
  };
  return {
    envelope: { ...envelope, config: normalizedConfig },
    config: normalizedConfig,
    themeMode,
    themePreset,
    resolvedTheme,
    language,
    ...(language !== prevLanguage ? { t: makeTranslator(language) } : {}),
  };
}

function handleValidatedEnvelope(
  envelope: ConfigEnvelope,
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
  options?: { silent?: boolean; secrets?: SecretUpdates },
): boolean {
  const nextFp = runtimeFingerprint(normalizeEnvelope(envelope).config);
  const running = Boolean(get().engine?.running);
  // 密码不在配置里，运行中改了密码要单独标记为待应用。
  const secretsChanged = running && Object.keys(options?.secrets ?? {}).length > 0;
  const appliedFp = secretsChanged ? "secrets-changed" : get().appliedRuntimeFingerprint;
  set({
    ...envelopePatch(envelope, get().language),
    busy: get().busy === "save" ? null : get().busy,
    saving: false,
    appliedRuntimeFingerprint: appliedFp,
    needsApply: Boolean(running && appliedFp && nextFp && appliedFp !== nextFp),
  });
  const errors = (envelope.validation ?? []).filter((issue) => issue.level === "error");
  if (errors.length > 0) {
    get().pushToast(
      "error",
      get().t("toast.validationFailed"),
      errors.map((issue) => issue.message).join("；"),
    );
    return false;
  }
  set({ lastSavedAt: Date.now() });
  if (!options?.silent) {
    get().pushToast("success", get().t("toast.saved"));
  }
  return true;
}

function handleConnectOutcome(
  outcome: ConnectOutcome,
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
) {
  set({
    engine: { ...outcome.engine, warnings: [...new Set([...(outcome.engine.warnings ?? []), ...(outcome.warnings ?? [])])] },
    vpn: outcome.vpn, tongji: outcome.tongji ?? null,
    campus: outcome.campus ?? get().campus,
    busy: null, failure: null,
  });
}

async function runConnection(
  mode: "connect" | "apply" | "restart",
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
) {
  if (get().busy) return false;
  const ticket = ++operation;
  set({ busy: mode, failure: null });
  try {
    await saveQueue;
    if (useNodes.getState().data.testing) await useNodes.getState().cancel();
    if (ticket !== operation) return false;
    const start = mode === "apply" ? api.applyConfig : mode === "restart" ? api.restartEngine : api.startEngine;
    const outcome = await start().catch(async (error) => {
      if (ticket !== operation || translateFailure(failureOf(error)).kind !== "lifecycle") throw error;
      await new Promise((resolve) => setTimeout(resolve, 1000));
      return ticket === operation ? start() : null;
    });
    if (ticket !== operation) return false;
    if (!outcome) {
      set({ busy: null });
      return false;
    }
    return await finishConnect(outcome, get, set, ticket);
  } catch (error) {
    if (ticket !== operation) return false;
    const failure = failureOf(error);
    set({ busy: null, failure: translateFailure(failure).kind === "cancelled" ? null : failure });
    void api.engineStatus().then((engine) => {
      if (ticket === operation) set({ engine });
    }).catch(() => undefined);
    void get().refreshSystemInfo();
    void get().loadLogs();
    return false;
  }
}

/** 连接成功后的界面同步，窗口和托盘发起的连接都走这里。 */
async function finishConnect(
  outcome: ConnectOutcome,
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
  ticket: number,
) {
  // 连接可能自动换用空闲端口，后续设置必须沿用后端实际采用的值。
  await syncConfig(get, set);
  if (ticket !== operation) return false;
  handleConnectOutcome(outcome, get, set);
  set({
    appliedRuntimeFingerprint: runtimeFingerprint(get().config),
    needsApply: false,
  });
  void get().refreshSystemInfo();
  void get().loadProxyGroups();
  void get().loadLogs();
  return true;
}

export const useAppStore = create<AppStore>()((set, get) => ({
  failure: null, initError: "", permission: false,
  ready: false,
  loading: true,
  busy: null,
  snapshot: null,
  config: null,
  envelope: null,
  engine: null,
  vpn: null,
  tongji: null,
  campus: null,
  subscription: null,
  system: null,
  core: null,
  presets: [],
  logs: [],
  proxyGroups: [],
  nodeCandidates: [],
  analytics: null,
  aiExposure: null,
  analyticsRange: "24h",
  traffic: [],
  themeMode: "dark",
  themePreset: DEFAULT_THEME_PRESET,
  resolvedTheme: "dark",
  language: "zh-CN",
  toasts: [],
  preview: null,
  update: null,
  updateChecking: false,
  updateDownloading: false,
  updateDialogOpen: false,
  saving: false,
  lastSavedAt: null,
  appliedRuntimeFingerprint: null,
  needsApply: false,

  init: async () => {
    if (initialized || initInFlight) return;
    initInFlight = true;
    set({ loading: true, initError: "" });

    if (!listenersRegistered) {
      listenersRegistered = true;
      onEvent(EVENTS.configChanged, () => { void syncConfig(get, set); });
      onEvent<EngineStatus>(EVENTS.engineStatus, (engine) => {
        if (get().busy === "disconnect" && engine.running) return;
        set({ engine, ...(engine.state === "starting" ? { failure: null } : {}) });
        if (engine.running) {
          void get().loadProxyGroups();
        } else if (engine.state === "idle" && !get().busy) {
          // 从托盘断开时不经过 disconnect()，在这里清掉上次连接留下的信息。
          set({ proxyGroups: [], appliedRuntimeFingerprint: null, needsApply: false });
        }
      });
      onEvent<VpnStatus>(EVENTS.vpnStatus, (vpn) => set({ vpn }));
      onEvent<VpnStatus>(EVENTS.tongjiStatus, (tongji) => set({ tongji }));
      onEvent<CampusStatus>(EVENTS.campusStatus, (campus) => set({ campus }));
      onEvent(EVENTS.proxySelected, () => {
        void get().loadProxyGroups();
        const { config, engine } = get();
        const nodes = useNodes.getState();
        if (config && !nodes.choosing && !nodes.data.testing) void nodes.sync(config, Boolean(engine?.running));
      });
      onEvent<ConnectOutcome>(EVENTS.trayConnected, (outcome) => {
        if (get().busy !== "disconnect") void finishConnect(outcome, get, set, operation);
      });
      onEvent<{ code: string; message: string; detail?: string }>(EVENTS.trayFailed, (error) => {
        const reason = new IpcError(error.message, error.code, error.detail);
        set({ failure: failureOf(reason) });
        void get().refreshSystemInfo();
        void get().loadLogs();
      });
      onEvent<TrafficPoint>(EVENTS.traffic, (point) => {
        set((state) => ({
          traffic: [...state.traffic, point].slice(-MAX_TRAFFIC_POINTS),
        }));
      });

      if (typeof window !== "undefined" && window.matchMedia) {
        window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
          if (get().themeMode === "system") {
            const theme = resolveTheme("system");
            applyThemeClass(theme, get().themePreset);
            set({ resolvedTheme: theme });
          }
        });
      }
    }

    try {
      const snapshot = normalizeSnapshot(await api.getSnapshot());
      const themeMode = snapshot.config.config.ui.theme;
      const themePreset = snapshot.config.config.ui.themePreset ?? DEFAULT_THEME_PRESET;
      const language = normalizeLanguage(snapshot.config.config.ui.language);
      const resolvedTheme = resolveTheme(themeMode);
      applyThemeClass(resolvedTheme, themePreset);
      const normalizedConfig: AppConfig = {
        ...snapshot.config.config,
        ui: { ...snapshot.config.config.ui, language, themePreset },
      };
      initialized = true;
      set({
        snapshot,
        ready: true,
        loading: false,
        config: normalizedConfig,
        envelope: { ...snapshot.config, config: normalizedConfig },
        engine: snapshot.engine,
        vpn: snapshot.vpn,
        tongji: snapshot.tongji,
        campus: snapshot.campus,
        subscription: snapshot.subscription,
        system: snapshot.system,
        core: snapshot.core,
        presets: snapshot.presets ?? [],
        logs: snapshot.logs ?? [],
        themeMode,
        themePreset,
        resolvedTheme,
        language,
        t: makeTranslator(language),
        appliedRuntimeFingerprint: snapshot.engine?.running
          ? runtimeFingerprint(snapshot.config.config)
          : null,
        needsApply: false,
      });

      if (!isTauri && !mockTrafficTimer) {
        const { mockTrafficPoint } = await import("@/lib/mock");
        // 浏览器预览：预填历史流量 + 每秒追加，便于图表预览
        const prefill: TrafficPoint[] = [];
        let previous: TrafficPoint | undefined;
        for (let index = 0; index < 45; index += 1) {
          previous = mockTrafficPoint(previous);
          prefill.push(previous);
        }
        set({ traffic: prefill });
        mockTrafficTimer = setInterval(() => {
          const state = get();
          if (!state.engine?.running) return;
          const previous = state.traffic[state.traffic.length - 1];
          set((current) => ({
            traffic: [...current.traffic, mockTrafficPoint(previous)].slice(-MAX_TRAFFIC_POINTS),
          }));
        }, 1000);
      }
      if (snapshot.engine?.running) {
        void get().loadProxyGroups();
      }
      // 启动后静默检查更新（不打扰用户；失败只在手动检查时提示）。
      if (snapshot.config.config.update?.autoCheck) {
        setTimeout(() => {
          void get().checkUpdate(false);
        }, 3000);
      }
    } catch (error) {
      initialized = false;
      set({ loading: false, ready: true, initError: failureOf(error).raw });
    } finally {
      initInFlight = false;
    }
  },

  t: makeTranslator("zh-CN"),

  refresh: async () => {
    const ownsBusy = !get().busy;
    if (ownsBusy) set({ busy: "refresh" });
    try {
      const snapshot = normalizeSnapshot(await api.getSnapshot());
      const language = normalizeLanguage(snapshot.config.config.ui.language);
      const themeMode = snapshot.config.config.ui.theme;
      const themePreset = snapshot.config.config.ui.themePreset ?? DEFAULT_THEME_PRESET;
      const resolvedTheme = resolveTheme(themeMode);
      applyThemeClass(resolvedTheme, themePreset);
      const normalizedConfig: AppConfig = {
        ...snapshot.config.config,
        ui: { ...snapshot.config.config.ui, language, themePreset },
      };
      set({
        snapshot,
        config: normalizedConfig,
        envelope: { ...snapshot.config, config: normalizedConfig },
        engine: snapshot.engine,
        vpn: snapshot.vpn,
        tongji: snapshot.tongji,
        campus: snapshot.campus ?? get().campus,
        subscription: snapshot.subscription,
        system: snapshot.system,
        core: snapshot.core,
        presets: snapshot.presets ?? [],
        logs: snapshot.logs ?? [],
        themeMode,
        themePreset,
        resolvedTheme,
        language,
        ...(language !== get().language ? { t: makeTranslator(language) } : {}),
      });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    } finally {
      if (ownsBusy && get().busy === "refresh") set({ busy: null });
    }
  },

  refreshSystemInfo: async () => {
    try {
      set({ system: await api.getSystemInfo() });
    } catch {
      set({ system: null });
    }
  },

  loadProxyGroups: async () => {
    try {
      const groups = await api.getProxyGroups();
      set({ proxyGroups: groups });
    } catch {
      set({ proxyGroups: [] });
    }
  },

  checkUpdate: async (force = true) => {
    set({ updateChecking: true });
    try {
      const info = await api.checkUpdate();
      const skipped = get().config?.update?.skippedVersion ?? null;
      set({ updateChecking: false, update: info });
      if (force && info.hasUpdate && info.latest !== skipped) {
        set({ updateDialogOpen: true });
      }
      return info;
    } catch (error) {
      set({ updateChecking: false });
      if (force) {
        get().pushToast("error", get().t("update.checkFailed"), messageOf(error));
      }
      return null;
    }
  },

  downloadUpdate: async () => {
    const info = get().update;
    if (!info) return false;
    if (!info.downloadUrl || !info.assetName) {
      await get().openPath(info.releaseUrl);
      return true;
    }
    if (get().updateDownloading) return false;
    set({ updateDownloading: true });
    try {
      await api.downloadUpdate(info.downloadUrl, info.assetName);
      set({ updateDownloading: false, updateDialogOpen: false });
      return true;
    } catch (error) {
      set({ updateDownloading: false });
      get().pushToast("error", get().t("update.openFailed"), messageOf(error));
      return false;
    }
  },

  skipUpdate: async (version) => {
    try {
      const envelope = await api.skipUpdateVersion(version);
      set({ ...envelopePatch(envelope, get().language), updateDialogOpen: false });
      get().pushToast("info", version ? get().t("update.skippedToast", { version }) : get().t("update.resumedToast"));
    } catch (error) {
      get().pushToast("error", get().t("update.checkFailed"), messageOf(error));
    }
  },

  openUpdateDialog: () => set({ updateDialogOpen: true }),
  closeUpdateDialog: () => set({ updateDialogOpen: false }),

  saveConfig: async (config, secrets = {}, options = {}) => {
    const run = async () => {
      set({ saving: true });
      try {
        const envelope = await api.saveConfig(withWireConfig(config), secrets);
        return handleValidatedEnvelope(envelope, get, set, { ...options, secrets });
      } catch (error) {
        set({ saving: false });
        get().pushToast("error", get().t("toast.saveFailed"), messageOf(error));
        return false;
      }
    };
    const next = saveQueue.then(run, run);
    saveQueue = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  },

  patchConfig: async (updater, options = {}) => {
    const run = async () => {
      const base = get().config;
      if (!base) return false;
      const before = get().needsApply;
      const nextConfig = updater(base);
      const nextThemeMode = nextConfig.ui.theme;
      const nextThemePreset = nextConfig.ui.themePreset ?? get().themePreset;
      const nextLanguage = normalizeLanguage(nextConfig.ui.language);
      const resolvedTheme = resolveTheme(nextThemeMode);
      applyThemeClass(resolvedTheme, nextThemePreset);
      const normalizedConfig: AppConfig = {
        ...nextConfig,
        ui: { ...nextConfig.ui, language: nextLanguage, themePreset: nextThemePreset },
      };
      const appliedFp = get().appliedRuntimeFingerprint;
      const nextFp = runtimeFingerprint(normalizedConfig);
      set({
        config: normalizedConfig,
        themeMode: nextThemeMode,
        themePreset: nextThemePreset,
        resolvedTheme,
        language: nextLanguage,
        ...(nextLanguage !== get().language ? { t: makeTranslator(nextLanguage) } : {}),
        saving: true,
        needsApply: Boolean(get().engine?.running && appliedFp && nextFp && appliedFp !== nextFp),
      });
      try {
        const envelope = await api.saveConfig(withWireConfig(normalizedConfig), options.secrets ?? {});
        return handleValidatedEnvelope(envelope, get, set, {
          silent: options.silent ?? true,
          secrets: options.secrets,
        });
      } catch (error) {
        const original = get().envelope;
        set({ saving: false, needsApply: before, ...(original ? envelopePatch(original, get().language) : { config: base }) });
        get().pushToast("error", get().t("toast.saveFailed"));
        return false;
      }
    };
    const next = saveQueue.then(run, run);
    saveQueue = next.then(() => undefined, () => undefined);
    return next;
  },

  importConfig: async (json, secrets = {}) => {
    if (get().busy) return false;
    set({ busy: "save" });
    try {
      const envelope = await api.importConfig(json, secrets);
      return handleValidatedEnvelope(envelope, get, set, { secrets });
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.saveFailed"), messageOf(error));
      return false;
    }
  },

  applyConfig: () => runConnection("apply", get, set),
  connect: () => runConnection("connect", get, set),
  restart: async () => { await runConnection("restart", get, set); },

  requestConnection: () => {
    const { engine, system, busy, config } = get();
    if (busy || !config) return;
    if (engine?.running) {
      void get().applyConfig();
    } else if (config.engine.tun.enabled && system && !system.helperRunning &&
      (system.os === "windows" ? !permissionExplained() : !system.helperInstalled)) {
      set({ permission: true });
    } else {
      void get().connect();
    }
  },

  authorize: async (choice) => {
    if (get().busy) return;
    if (!get().permission && choice === "cancel") return;
    set({ permission: false });
    if (choice === "cancel") return;
    if (choice === "windows") {
      try { localStorage.setItem(EXPLAINED, "true"); } catch { /* 无法保存时下次再解释 */ }
    }
    if (choice === "browser") {
      if (!await get().patchConfig((c) => ({ ...c, engine: {
        ...c.engine, systemProxy: true, tun: { ...c.engine.tun, enabled: false },
      } }))) return;
    } else if (choice === "install") {
      set({ busy: "helper", failure: null });
      try {
        const result = await api.installHelper();
        if (!result.ok) throw result;
        await get().refreshSystemInfo();
        set({ busy: null });
      } catch (error) {
        const failure = failureOf(error);
        if (!failure.code?.startsWith("helper")) failure.code = "helper";
        set({ busy: null, failure });
        return;
      }
    }
    if (get().engine?.running) await get().restart();
    else await get().connect();
  },

  repair: async (failure) => {
    if (get().busy) return;
    const action = failure ? translateFailure(failure).action : "restart";
    if (action === "disconnect") return get().disconnect();
    if (action === "managed") {
      const key = failure?.second ? "tongjiVpn" : "campusVpn";
      const config = get().config!;
      const needsAccount = (failure?.second || config.campusVpn.protocol !== "atrust") && !config[key].username.trim();
      const ok = await get().patchConfig((c) => ({ ...c, [key]: { ...c[key], managed: true } }));
      if (!ok) return;
      if (needsAccount) {
        set({ failure: { ...failure, raw: "", code: "incomplete", errorKind: null } });
        return;
      }
    }
    if (action === "ports") {
      set({ busy: "repair" });
      try {
        const result = await api.repairPorts();
        if (!result.ok) throw result;
        const envelope = await api.getConfig();
        set({ ...envelopePatch(envelope, get().language), busy: null });
      } catch (error) {
        set({ failure: failureOf(error), busy: null });
        return;
      }
    }
    await get().restart();
  },

  disconnect: async () => {
    if (get().busy === "disconnect") return;
    // 先让旧连接的返回值失效，不能等待 start_engine 完成才取消。
    const ticket = ++operation;
    set({ busy: "disconnect", failure: null, permission: false });
    const nodes = useNodes.getState();
    if (nodes.data.testing) void api.cancelNodeTest().catch(() => undefined);
    nodes.invalidate();
    try {
      const engine = await api.stopEngine();
      set({
        engine, vpn: null, tongji: null, traffic: [], proxyGroups: [], busy: null, failure: null,
        appliedRuntimeFingerprint: null, needsApply: false,
      });
    } catch (error) {
      set({ busy: null, failure: failureOf(error) });
      void api.engineStatus().then((engine) => {
        if (ticket === operation) set({ engine });
      }).catch(() => undefined);
    } finally {
      void get().refreshSystemInfo();
      void get().loadLogs();
    }
  },

  refreshCampus: async () => {
    try {
      const campus = await api.refreshCampus();
      set({ campus });
      get().pushToast("info", get().t("toast.campusRefreshed"));
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  setCampusOverride: async (value) => {
    try {
      const campus = await api.setCampusOverride(value);
      set({ campus });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  importSubscription: async (url, name, onError) => {
    if (get().busy) return false;
    set({ busy: "subscription" });
    try {
      if (useNodes.getState().data.testing) await useNodes.getState().cancel();
      const subscription = await api.importSubscription(url, name);
      set({ subscription, busy: null });
      await get().refresh();
      return true;
    } catch (error) {
      set({ busy: null });
      if (onError) onError(failureOf(error).raw);
      else get().pushToast("error", get().t("toast.importFailed"), messageOf(error));
      return false;
    }
  },

  addSubscription: async (url, name, onError) => {
    if (get().busy) return false;
    set({ busy: "subscription-add" });
    try {
      const envelope = await api.addSubscription(url, name);
      set({ ...envelopePatch(envelope, get().language), busy: null, lastSavedAt: Date.now() });
      get().pushToast("success", get().t("toast.saved"));
      return true;
    } catch (error) {
      set({ busy: null });
      if (onError) onError(failureOf(error).raw);
      else get().pushToast("error", get().t("toast.saveFailed"), messageOf(error));
      return false;
    }
  },

  selectSubscription: async (id) => {
    if (get().busy) return false;
    set({ busy: "subscription-select" });
    try {
      if (useNodes.getState().data.testing) await useNodes.getState().cancel();
      const subscription = await api.selectSubscription(id);
      set({ subscription, busy: null });
      get().pushToast("success", get().t("setupSubscription.switchedToast"));
      await get().refresh();
      return true;
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return false;
    }
  },

  deleteSubscription: async (id) => {
    if (get().busy) return false;
    set({ busy: "subscription-delete" });
    try {
      if (useNodes.getState().data.testing) await useNodes.getState().cancel();
      const envelope = await api.deleteSubscription(id);
      set({ ...envelopePatch(envelope, get().language), busy: null });
      await get().refresh();
      return true;
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return false;
    }
  },

  testSubscription: async (url, onError) => {
    if (get().busy) return null;
    set({ busy: "subscription-test" });
    try {
      const info = await api.testSubscription(url);
      set({ busy: null });
      get().pushToast(
        "success",
        get().t("toast.testOk"),
        get().t("common.nodesUnit", { count: info.proxyCount }),
      );
      return info;
    } catch (error) {
      set({ busy: null });
      if (onError) onError(failureOf(error).raw);
      else get().pushToast("error", get().t("toast.testFailed"), messageOf(error));
      return null;
    }
  },

  refreshSubscription: async () => {
    if (get().busy) return;
    set({ busy: "subscription" });
    try {
      if (useNodes.getState().data.testing) await useNodes.getState().cancel();
      const subscription = await api.refreshSubscription();
      set({ subscription, busy: null });
      await get().refresh();
      get().pushToast("success", get().t("toast.subscriptionRefreshed"));
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.refreshFailed"), messageOf(error));
    }
  },

  testVpn: async (tongji = false) => {
    if (get().busy) return null;
    const ticket = operation;
    set({ busy: "vpn-test" });
    try {
      const result = await api.testVpnConnection(tongji);
      if (ticket !== operation) return null;
      if (result.ok) {
        const envelope = await api.getConfig().catch(() => null);
        if (envelope && ticket === operation) set({ envelope });
      }
      return result;
    } catch (error) {
      return ticket === operation ? { ok: false, message: failureOf(error).raw, logLines: [] } : null;
    } finally {
      if (get().busy === "vpn-test") set({ busy: null });
    }
  },

  clearVpnSession: async () => {
    if (get().busy) return false;
    set({ busy: "vpn-clear" });
    try {
      const envelope = await api.clearVpnSession();
      set({
        ...envelopePatch(envelope, get().language),
        busy: null,
      });
      get().pushToast("info", get().t("setupCampus.sessionCleared"));
      return true;
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return false;
    }
  },

  testSsh: async (host, port) => {
    if (get().busy) return null;
    set({ busy: "ssh-test" });
    try {
      const result = await api.testSsh(host, port);
      set({ busy: null });
      return result;
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.testFailed"), messageOf(error));
      return null;
    }
  },

  loadAnalytics: async (range) => {
    const nextRange = range ?? get().analyticsRange;
    try {
      const data = await api.getAnalytics(nextRange);
      set({ analytics: data, analyticsRange: nextRange });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  loadAiExposure: async (range) => {
    const nextRange = range ?? get().analyticsRange;
    try {
      const data = await api.getAiExposure(nextRange);
      set({ aiExposure: data });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  updateAiDomains: async (domains) => {
    try {
      const normalized = await api.setAiDomains(domains);
      const analytics = get().analytics;
      set({ analytics: analytics ? { ...analytics, aiDomains: normalized } : analytics });
      get().pushToast("success", get().t("analytics.aiSaved"), `${normalized.length}`);
      return true;
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return false;
    }
  },

  loadNodeCandidates: async () => {
    try {
      const candidates = await api.getNodeCandidates();
      set({ nodeCandidates: candidates });
    } catch (error) {
      set({ nodeCandidates: [] });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  chooseNode: async (name) => {
    if (get().busy || get().saving) return false;
    const nodes = useNodes.getState();
    if (nodes.legacy && !name) {
      const ok = await get().patchConfig((c) => ({ ...c, nodeSelection: { ...c.nodeSelection, mode: "auto", selected: null } }));
      if (ok && get().engine?.running) await get().applyConfig();
      if (ok) await nodes.sync(get().config!, Boolean(get().engine?.running));
      return ok;
    }
    if (!await nodes.choose(name)) return false;
    const config = get().config;
    if (config) {
      const next = { ...config, nodeSelection: {
        ...config.nodeSelection, mode: name ? "manual" as const : "auto" as const, selected: name,
      } };
      const envelope = get().envelope;
      set({ config: next, envelope: envelope && { ...envelope, config: next } });
    }
    void get().loadProxyGroups();
    return true;
  },

  selectProxy: async (group, name) => {
    try {
      await api.selectProxy(group, name);
      await get().loadProxyGroups();
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  testProxyDelay: async () => {
    if (get().busy) return;
    set({ busy: "delay" });
    try {
      const groups = get().proxyGroups;
      const auto = groups.find((group) => group.kind === "URLTest") ?? groups[0];
      if (auto) await api.testProxyDelay(auto.name);
      await get().loadProxyGroups();
    } catch (error) {
      get().pushToast("error", get().t("toast.testFailed"), messageOf(error));
    } finally {
      if (get().busy === "delay") set({ busy: null });
    }
  },

  detectVpnBinary: async () => {
    try {
      return await api.detectVpnBinary();
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return null;
    }
  },

  installHelper: async () => {
    if (get().busy) return;
    set({ busy: "helper" });
    try {
      const result = await api.installHelper();
      set({ busy: null });
      if (!result.ok) throw result;
      get().pushToast("success", get().t("toast.helperInstalled"));
      await get().refresh();
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  uninstallHelper: async () => {
    if (get().busy) return;
    set({ busy: "helper" });
    try {
      const result = await api.uninstallHelper();
      if (!result.ok) throw result;
      set({ busy: null });
      get().pushToast("info", get().t("toast.done"));
      await get().refresh();
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  startHelperElevated: async () => {
    if (get().busy) return;
    set({ busy: "helper" });
    try {
      const result = await api.startHelperElevated();
      if (!result.ok) throw result;
      set({ busy: null });
      get().pushToast("info", get().t("toast.done"));
      await get().refresh();
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  setSystemProxy: async (enabled) => {
    try {
      const result = await api.setSystemProxy(enabled);
      if (!result.ok) throw result;
      get().pushToast("info", get().t("toast.done"));
      await get().refresh();
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  setAutostart: async (enabled) => {
    if (get().busy) return;
    set({ busy: "autostart" });
    try {
      const result = await api.setAutostart(enabled);
      if (!result.ok) throw result;
      get().pushToast("info", get().t("toast.done"));
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    } finally {
      // 成功或失败都回读系统，避免乐观开关停在错误状态。
      await get().refresh();
      set({ busy: null });
    }
  },

  setThemeMode: (mode) => {
    const theme = resolveTheme(mode);
    applyThemeClass(theme, get().themePreset);
    set({ themeMode: mode, resolvedTheme: theme });
    if (get().config) {
      void get().patchConfig(
        (current) => ({ ...current, ui: { ...current.ui, theme: mode } }),
        { silent: true },
      );
    }
  },

  setThemePreset: (preset) => {
    applyThemeClass(get().resolvedTheme, preset);
    set({ themePreset: preset });
    if (get().config) {
      void get().patchConfig(
        (current) => ({ ...current, ui: { ...current.ui, themePreset: preset } }),
        { silent: true },
      );
    }
  },

  setLanguage: (language) => {
    const normalized = normalizeLanguage(language);
    set({ language: normalized, t: makeTranslator(normalized) });
    if (get().config) {
      void get().patchConfig(
        (current) => ({ ...current, ui: { ...current.ui, language: normalized } }),
        { silent: true },
      );
    }
  },

  pushToast: (kind, title, message) => {
    const item: ToastItem = { id: newId(), kind, title, message: kind === "error" ? undefined : message };
    set((state) => ({ toasts: [...state.toasts.filter((old) => old.title !== title && old.kind !== "error"), item].slice(-2) }));
    setTimeout(() => {
      set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== item.id) }));
    }, message ? 9000 : 4200);
  },

  dismissToast: (id) => {
    set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) }));
  },

  loadLogs: async (limit = 200) => {
    try {
      const logs = await api.getLogs(limit);
      set({ logs });
    } catch {
      // 日志读取失败不影响主流程
    }
  },

  clearLogs: async () => {
    try {
      await api.clearLogs();
      set({ logs: [] });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  loadPreview: async () => {
    try {
      const preview = await api.previewConfig();
      set({ preview });
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  diagnose: async (input) => {
    try {
      return await api.diagnoseTarget(input);
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return null;
    }
  },

  validateRules: async (rules) => {
    try {
      const result = await api.validateRules(rules);
      if (!result.invalid.length && !result.warnings?.length) {
        get().pushToast("success", get().t("toast.rulesValid"));
      }
      return result;
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return null;
    }
  },

  exportDiagnostics: async () => {
    try {
      const result = await api.exportDiagnostics();
      if (!result.ok) throw result;
      const file = result.detail?.split(/[\\/]/).pop() ?? "";
      const opened = await api.openPath("logs").then((r) => r.ok, () => false);
      get().pushToast("success", get().t("toast.diagnosticsExported"),
        opened ? get().t("toast.diagnosticsHint", { file }) : result.detail ?? undefined);
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  openPath: async (target) => {
    try {
      await api.openPath(target);
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
    }
  },

  exportConfig: async () => {
    try {
      return await api.exportConfig();
    } catch (error) {
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return null;
    }
  },

  resetConfig: async () => {
    if (get().busy) return false;
    set({ busy: "reset" });
    try {
      const envelope = await api.resetConfig();
      set({
        ...envelopePatch(envelope, get().language),
        busy: null,
      });
      await get().refresh();
      return true;
    } catch (error) {
      set({ busy: null });
      get().pushToast("error", get().t("toast.failed"), messageOf(error));
      return false;
    }
  },
}));

/** 测试/调试用：停止 mock 定时器。 */
export function stopMockTraffic(): void {
  if (mockTrafficTimer) {
    clearInterval(mockTrafficTimer);
    mockTrafficTimer = null;
  }
}
