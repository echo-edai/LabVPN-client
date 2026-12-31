/**
 * 浏览器预览模式（非 Tauri）下的后端 Mock。
 *
 * 作用：
 * 1. 让 `npm run dev:web` 可以直接在浏览器里设计与走查 UI；
 * 2. 让截图/自动化测试无需启动 Rust 侧；
 * 3. 前端所有命令都必须在这里有对应实现，保证接口契约清晰。
 */
import { gatewayOf, schoolOf } from "@/lib/campus";
import { translate } from "@/locales";
import { scene, query, mockNodes, mockTest, stopMockTest, emitMock } from "./mockNodes";
import { EVENTS, APP_VERSION, campusPasswordKey, campusSessionKey, GROUP, SECRET_KEYS } from "@/lib/constants";
import type {
  AiDomainSeries,
  AiExposureData,
  AnalyticsData,
  AppConfig,
  AppSnapshot,
  CampusStatus,
  ConfigEnvelope,
  CoreInfo,
  DiagnosticsResult,
  EgressSampleDto,
  EngineStatus,
  ExistingVpn,
  ImportedRulesStatus,
  LiveHit,
  LiveRoute,
  LogEntry,
  OperationResult,
  PresetInfo,
  PreviewResult,
  ProxyGroupInfo,
  RuleValidation,
  RuleImportPreview,
  SshTestResult,
  SubscriptionInfo,
  SystemInfo,
  TrafficPoint,
  VpnLogAnalysis,
  VpnStatus,
  VpnTestResult,
  VpnErrorKind,
  ConnectOutcome,
  UpdateInfo,
  ValidationIssue,
} from "@/lib/types";

/** 实时命中示例，覆盖每一种走向。 */
const liveHits: LiveHit[] = [
  { target: "www.fudan.edu.cn", rule: "RULE-SET,FDUDomain", chain: [GROUP.campus, GROUP.fdu], connections: 3, upload: 18_420, download: 962_300 },
  { target: "10.134.140.20", rule: "RULE-SET,FDUIP", chain: [GROUP.campus, GROUP.fdu], connections: 1, upload: 5_210, download: 41_800 },
  { target: "api.anthropic.com", rule: "RULE-SET,ProxyServices", chain: [GROUP.proxy, GROUP.auto, "日本 01"], connections: 2, upload: 84_100, download: 1_310_000 },
  { target: "www.bilibili.com", rule: "RULE-SET,ChinaDomainFallback", chain: ["DIRECT"], connections: 6, upload: 32_000, download: 18_400_000 },
  { target: "git.internal.example.com", rule: "DOMAIN-SUFFIX,git.internal.example.com", chain: [GROUP.ssh, "🖥 SSH-203.0.113.9"], connections: 1, upload: 2_900, download: 7_600 },
  { target: "news.example.org", rule: "MATCH", chain: [GROUP.final, GROUP.proxy, GROUP.auto, "日本 01"], connections: 1, upload: 1_100, download: 52_000 },
];

/** 诊断示例：www.example.org 的实际走向与离线推算不同，10.x 连不上。 */
function liveRouteOf(host: string, rule: string, outbound: string): LiveRoute {
  if (host === "www.example.org") return { rule: "RULE-SET,MetaCn", chain: ["DIRECT"], error: null };
  const text = rule.replace(/ \(.*\)$/, "").split(",").slice(0, rule.startsWith("MATCH") ? 1 : 2).join(",");
  if (host.startsWith("10.")) return { rule: text, chain: [outbound], error: "dial tcp 10.1.2.3:443: i/o timeout" };
  const exit: Record<string, string[]> = {
    [GROUP.campus]: [GROUP.campus, GROUP.fdu],
    [GROUP.tongji]: [GROUP.tongji, GROUP.tongjiVpn],
    [GROUP.proxy]: [GROUP.proxy, GROUP.auto, "日本 01"],
    [GROUP.final]: [GROUP.final, GROUP.proxy, GROUP.auto, "日本 01"],
    [GROUP.ssh]: [GROUP.ssh, "🖥 SSH-203.0.113.9"],
  };
  return { rule: text, chain: exit[outbound] ?? [outbound], error: null };
}

const delay = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const now = () => new Date().toISOString();

function defaultConfig(): AppConfig {
  return {
    version: 3,
    subscription: {
      enabled: true,
      url: "https://sub.example.com/api?token=DEMO-TOKEN",
      name: "主节点池",
      activeId: "sub-demo-1",
      profiles: [
        {
          id: "sub-demo-1",
          name: "主节点池",
          url: "https://sub.example.com/api?token=DEMO-TOKEN",
          proxyCount: 68,
          lastUpdated: now(),
          traffic: {
            upload: 8_912_345_678,
            download: 47_231_678_901,
            total: 429_496_729_600,
            expire: Math.floor(Date.now() / 1000) + 86_400 * 62,
          },
        },
        {
          id: "sub-demo-2",
          name: "备用高速线路",
          url: "https://backup.example.org/clash?token=DEMO-2",
          proxyCount: 32,
          lastUpdated: now(),
          traffic: null,
        },
      ],
      updateIntervalHours: 12,
      userAgent: "clash-verge/v2.4.2",
      useRemoteProvider: true,
      lastUpdated: now(),
      traffic: {
        upload: 8_912_345_678,
        download: 47_231_678_901,
        total: 429_496_729_600,
        expire: Math.floor(Date.now() / 1000) + 86_400 * 62,
      },
      proxyCount: 68,
      fetchMode: "auto",
      fetchProxy: null,
    },
    tongjiVpn: { enabled: false, managed: true, username: "", socksPort: 11081, domains: [] },
    campusVpn: {
      enabled: true,
      managed: true,
      protocol: "atrust",
      loginDomain: "",
      username: "21300000000",
      passwordRef: SECRET_KEYS.campusPassword,
      totpSecretRef: null,
      server: "vpn.fudan.edu.cn",
      port: 443,
      serverIpOverride: null,
      socksPort: 11080,
      binaryPath: null,
      extraArgs: [],
      autoDetectCampus: true,
      skipWhenOnCampus: true,
      probeTargets: [
        { name: "校内网关(Ping)", host: "10.134.140.1", port: 0, protocol: "icmp", weight: 100, timeoutMs: 2000 },
        { name: "校内镜像站", host: "10.176.52.2", port: 443, protocol: "tcp", weight: 100, timeoutMs: 1500 },
        { name: "校内 DNS(UDP)", host: "202.120.224.26", port: 53, protocol: "udpDns", weight: 90, timeoutMs: 1500 },
        { name: "校内 DNS(TCP)", host: "202.120.224.26", port: 53, protocol: "tcp", weight: 70, timeoutMs: 1500 },
        { name: "校内应用服务", host: "10.203.8.198", port: 443, protocol: "tcp", weight: 50, timeoutMs: 1500 },
      ],
      campusCidrs: ["10.188.0.0/16", "202.120.0.0/16", "2001:da8:8001::/48"],
      customProxyDomains: ["science.org", "nature.com"],
      proxyAll: true,
      disableFduConfig: false,
      disableFduDns: false,
      keepaliveHost: "223.5.5.5",
      keepalivePort: 53,
      portForwarding: null,
    },
    sshProxy: {
      enabled: true,
      host: "203.0.113.10",
      port: 22,
      username: "lab",
      auth: "privateKey",
      passwordRef: SECRET_KEYS.sshPassword,
      privateKeyPath: "~/.ssh/id_ed25519",
      privateKeyPassphraseRef: null,
      hostKeys: [],
      routes: [{ value: "git.internal.example.com" }, { value: "10.8.0.0/24" }],
    },
    nodeSelection: {
      mode: "auto",
      selected: null,
      testUrl: "http://www.gstatic.com/generate_204",
      intervalSeconds: 300,
      toleranceMs: 50,
    },
    analytics: {
      enabled: true,
      sampleIntervalSeconds: 15,
      egressIntervalSeconds: 300,
      retentionDays: 90,
      aiDomains: ["chatgpt.com", "openai.com", "claude.ai", "anthropic.com", "gemini.google.com"],
    },
    routing: {
      preset: "smart",
      customRules: ["DOMAIN-SUFFIX,openai.com,🚀 代理", "DOMAIN-SUFFIX,github.com,🚀 代理"],
      customRulesHighPriority: false,
      adblock: true,
      geoRules: true,
      enhancedRules: false,
      dns: {
        fakeIp: true,
        nameservers: ["223.5.5.5", "119.29.29.29"],
        proxyServerNameservers: ["223.5.5.5"],
        campusDns: "202.120.224.26",
        fakeIpFilterExtra: [],
      },
      extraCampusDomains: ["cc98.org"],
    },
    engine: {
      mixedPort: 7897,
      controllerPort: 9097,
      controllerSecretRef: SECRET_KEYS.controllerSecret,
      tun: {
        enabled: true,
        stack: "mixed",
        mtu: 1500,
        dnsHijack: true,
        strictRoute: false,
        routeExcludeExtra: [],
      },
      systemProxy: true,
      allowLan: false,
      ipv6: false,
      logLevel: "info",
      connectOnLaunch: false,
      closeOtherProxies: false,
    },
    ui: {
      theme: "dark",
      language: "zh-CN",
      tray: true,
      autoLaunch: false,
      setupCompleted: true,
      setupStep: 3,
      trafficGraph: true,
    },
    update: {
      autoCheck: true,
      skippedVersion: null,
    },
  };
}

let config = defaultConfig();
let runningRouting = config.routing;
let mockAtrustSessionCached = true;
const mockSavedSecrets = new Set<string>([SECRET_KEYS.campusPassword, SECRET_KEYS.controllerSecret]);
const mockTongjiPasswordKey = campusPasswordKey({ protocol: "motionpro", server: gatewayOf("tongji", "motionpro") });

const fudanSignals: CampusStatus["signals"] = [
  { kind: "ipRange", name: "本地 IP 段", ok: true, weight: 80, reliable: true, detail: "10.188.1.10（en0）命中 10.188.0.0/16" },
  { kind: "tcpProbe", name: "TCP 校内镜像站", ok: true, weight: 100, reliable: true, detail: "8ms；已绑定 en0" },
  { kind: "dnsProbe", name: "DNS 校内 DNS(UDP)", ok: true, weight: 90, reliable: true, detail: "14ms（DNS 应答）；已绑定 en0" },
  { kind: "tcpProbe", name: "TCP 校内 DNS(TCP)", ok: true, weight: 70, reliable: true, detail: "12ms；已绑定 en0" },
  { kind: "tcpProbe", name: "TCP 校内应用服务", ok: false, weight: 50, reliable: true, detail: "1500ms（timed out）；已绑定 en0" },
];

const campusStatus = (): CampusStatus => {
  const tongji = schoolOf(config.campusVpn.server) === "tongji";
  return {
    onCampus: !tongji,
    confidence: tongji ? 0 : 0.86,
    reliable: !tongji,
    checkedAt: now(),
    interface: "en0",
    manualOverride: null,
    signals: tongji ? [] : fudanSignals,
  };
};

let engine: EngineStatus = {
  state: "running",
  mode: "tun",
  running: true,
  tunEnabled: true,
  helperMode: true,
  mixedPort: 7897,
  controllerPort: 9097,
  pid: 48213,
  startedAt: new Date(Date.now() - 2 * 3600 * 1000).toISOString(),
  lastError: null,
  warnings: [],
};

let vpn: VpnStatus = {
  enabled: true,
  state: "reusing",
  managed: true,
  socksPort: 11080,
  binaryPath: "/Users/lab/LocalDocuments/fdu-connect/fdu-connect",
  pid: 48204,
  message: "端口 11080 已有 fdu-connect 实例，直接复用",
  lastError: null,
  existingInstance: true,
};

let campus = campusStatus();
let installed = scene !== "fresh" && query.get("os") !== "windows";
// service=off 表示装过但没在运行，其他值是旧版本号
const service = query.get("service");
let serviceVersion: string = service && service !== "off" ? service : APP_VERSION;
let helperRunning = installed && service !== "off";
let generation = 0;
let testGeneration = 0;
let portBusy = scene === "port-error";
let failImport = query.get("fault") === "subscription";
let failOnSwitch = query.get("fault") === "campus";
let startFailure = query.get("startError");

function subscriptionChanged() {
  const { selected, mode } = config.nodeSelection;
  if (mode === "manual" && !mockNodes(config, false).nodes.some((node) => node.name === selected)) {
    config.nodeSelection = { ...config.nodeSelection, mode: "auto", selected: null };
  }
  emitMock(EVENTS.configChanged, null);
}

function clearProfile() {
  config.ui.setupCompleted = false;
  config.ui.setupStep = 0;
  config.sshProxy.enabled = false;
  config.campusVpn.username = "";
  config.campusVpn.customProxyDomains = [];
  config.routing.extraCampusDomains = [];
  mockAtrustSessionCached = false;
  mockSavedSecrets.clear();
}

function clearSubscription() {
  config.subscription = { ...config.subscription, enabled: false, name: "", url: "", activeId: null,
    traffic: null, profiles: [], lastUpdated: null, proxyCount: null };
}

function mockFailure(kind: VpnErrorKind) {
  campus = { ...campus, onCampus: false, signals: [], confidence: 0 };
  vpn = { ...vpn, state: "error", errorKind: kind, lastError: "SOCKS5 127.0.0.1:11080 handshake timeout" };
  emitMock(EVENTS.vpnStatus, vpn);
}

if (query.get("theme") === "light") config.ui.theme = "light";
if (query.get("lang") === "en") {
  config.ui.language = "en-US";
  config.subscription.name = translate("en-US", "mock.main");
  config.subscription.profiles?.forEach((p, i) => { p.name = translate("en-US", i ? "mock.backup" : "mock.main"); });
}
if (scene === "fresh" || scene === "no-sub") clearSubscription();
if (scene === "fresh") {
  clearProfile();
  campus = { ...campus, onCampus: false, signals: [], confidence: 0 };
}
if (["fresh", "idle", "connecting", "port-error", "testing"].includes(scene)) {
  engine = { ...engine, running: false, mode: null, state: scene === "connecting" ? "starting" : "idle",
    pid: null, startedAt: null, tunEnabled: false, helperMode: false };
  vpn = { ...vpn, state: "stopped", pid: null, message: null };
}
if (portBusy) engine = { ...engine, state: "error", lastError: "Port 7897 already in use" };
if (scene === "dual" || scene === "sign-in") {
  config.tongjiVpn = { ...config.tongjiVpn, enabled: true, username: "student" };
  mockSavedSecrets.add(mockTongjiPasswordKey);
}
if (scene === "reuse") {
  config.campusVpn.managed = false;
  vpn.managed = false;
  mockFailure("reuseUnavailable");
}
if (scene === "campus-error") mockFailure("timeout");
if (scene === "hints") engine = { ...engine, warnings: ["诊断：不显示在首页",
  "电脑开着“自动代理”，有些软件可能不走 LabVPN / Automatic proxy is on, some apps may not use LabVPN",
  "校内网站可能打不开，请重新连接 / Campus sites may be unavailable, please reconnect"] };
let rejected = scene === "sign-in";


const presets: PresetInfo[] = [
  {
    id: "smart",
    label: "智能分流",
    description: "校内走 VPN、国内直连、国外与 AI 走订阅。未收录流量默认走订阅，避免直连暴露地址",
    recommended: true,
    chinaDirect: true,
    adblock: false,
  },
  {
    id: "minimal",
    label: "极简模式",
    description: "仅区分校内 / SSH / 订阅三类出口，不做国内直连",
    recommended: false,
    chinaDirect: false,
    adblock: false,
  },
  {
    id: "strict",
    label: "严格分流",
    description: "开启广告拦截。国内域名与 IP 直连，AI 与其余流量走订阅",
    recommended: false,
    chinaDirect: true,
    adblock: true,
  },
  {
    id: "global",
    label: "全局代理",
    description: "所有流量都走代理（仍保留防环与局域网直连）",
    recommended: false,
    chinaDirect: false,
    adblock: false,
  },
  {
    id: "direct",
    label: "全部直连",
    description: "全部直连，仅用于排查网络问题",
    recommended: false,
    chinaDirect: false,
    adblock: false,
  },
];

let logs: LogEntry[] = [
  {
    id: 1,
    ts: "19:41:02",
    level: "info",
    source: "app",
    message: "LabVPN 启动：配置版本 1，核心 Mihomo Meta v1.19.32（resource）",
  },
  { id: 2, ts: "19:41:02", level: "info", source: "campus", message: "校园网检测：校内网络（置信度 86%）" },
  { id: 3, ts: "19:41:03", level: "info", source: "vpn", message: "检测到已有 fdu-connect 实例，复用现有 SOCKS 出口" },
  { id: 4, ts: "19:41:04", level: "info", source: "core", message: "已通过特权 helper 启动 TUN 核心" },
  { id: 5, ts: "19:41:06", level: "info", source: "core", message: "核心就绪：Mihomo Meta v1.19.32（控制端口 9097）" },
  {
    id: 6,
    ts: "19:41:06",
    level: "info",
    source: "orchestrator",
    message: "连接完成：mode=tun 校内=true vpn=reusing mixed-port=7897",
  },
  {
    id: 7,
    ts: "19:41:07",
    level: "warn",
    source: "core",
    message: "已预制全面分流：AI 与常见国外服务立即走订阅。MetaCubeX 规则集每日从镜像更新，不依赖 geosite.dat",
  },
  { id: 8, ts: "19:42:11", level: "info", source: "vpn", message: "KeepAlive: OK" },
  { id: 9, ts: "19:45:30", level: "info", source: "subscription", message: "订阅已更新：68 个节点，12 个代理组" },
  { id: 10, ts: "19:46:00", level: "info", source: "engine", message: "切换代理组：🎓 校内 -> DIRECT" },
];

let logId = logs.length;

function pushLog(level: LogEntry["level"], source: string, message: string) {
  logId += 1;
  logs = [...logs.slice(-400), { id: logId, ts: new Date().toTimeString().slice(0, 8), level, source, message }];
}

const proxyGroups = (): ProxyGroupInfo[] => [
  {
    name: GROUP.proxy,
    kind: "Selector",
    now: "♻️ 自动选择",
    all: ["♻️ 自动选择", "🇭🇰 香港 01", "🇯🇵 日本 01", "🇸🇬 新加坡 01", "DIRECT"],
    delay: 46,
  },
  {
    name: GROUP.auto,
    kind: "URLTest",
    now: "🇸🇬 新加坡 01",
    all: ["🇭🇰 香港 01", "🇯🇵 日本 01", "🇸🇬 新加坡 01"],
    delay: 46,
  },
  { name: GROUP.campus, kind: "Selector", now: "DIRECT", all: ["DIRECT", "🏫 校内 VPN"], delay: null },
  ...(config.tongjiVpn.enabled
    ? [{ name: GROUP.tongji, kind: "Selector", now: GROUP.tongjiVpn, all: [GROUP.tongjiVpn, "REJECT"], delay: null }]
    : []),
  { name: GROUP.ssh, kind: "Selector", now: "DIRECT", all: ["DIRECT", "🖥 SSH-203.0.113.10", GROUP.proxy], delay: null },
  { name: GROUP.adblock, kind: "Selector", now: "REJECT", all: ["REJECT", "DIRECT"], delay: null },
  { name: GROUP.final, kind: "Selector", now: GROUP.proxy, all: [GROUP.proxy, "DIRECT"], delay: null },
];

const subscriptionInfo = (): SubscriptionInfo => ({
  enabled: config.subscription.enabled,
  name: config.subscription.name,
  urlMasked: "https://sub.example.com/api?token=***",
  proxyCount: config.subscription.proxyCount ?? 0,
  groupCount: 12,
  lastUpdated: config.subscription.lastUpdated,
  traffic: config.subscription.traffic,
  warnings: [],
  format: "Clash / mihomo 配置",
  localOnly: config.subscription.url.startsWith("file://"),
  proxyNames: mockNodes(config, engine.running).nodes.map((node) => node.name),
});

const systemInfo = (): SystemInfo => ({
  os: query.get("os") || "macos",
  arch: "aarch64",
  appVersion: APP_VERSION,
  helperInstalled: installed,
  helperRunning,
  helperVersion: serviceVersion,
  defaultInterface: "en0",
  wifiSsid: schoolOf(config.campusVpn.server) === "tongji" ? "home-wifi" : "fduwireless.1x",
  systemProxyEnabled: false,
  existingVpn: {
    binaryPath: "/Users/lab/LocalDocuments/fdu-connect/fdu-connect",
    socksPort: 11080,
    running: true,
    serviceLabel: "com.fdu-connect",
  },
  portConflicts: [],
  campusOverride: null,
  coreVersion: "Mihomo Meta v1.19.32",
  appUptimeSecs: 1287,
});

const coreInfo = (): CoreInfo => ({
  binaryPath: "/Applications/LabVPN.app/Contents/Resources/bin/mihomo",
  version: "Mihomo Meta v1.19.32",
  source: "resource",
});

const validation = (): ValidationIssue[] => {
  const issues: ValidationIssue[] = [];
  if (config.campusVpn.enabled && config.campusVpn.managed) {
    if (config.campusVpn.protocol === "atrust") {
      if (!config.campusVpn.server.trim()) {
        issues.push({ field: "campusVpn.server", level: "error", message: "请填写 VPN 服务器地址" });
      }
    } else if (!config.campusVpn.username.trim()) {
      const motionpro = config.campusVpn.protocol === "motionpro";
      issues.push({
        field: "campusVpn.username",
        level: "error",
        message: motionpro ? "请填写统一身份认证账号" : "请填写上网账号",
      });
    }
  }
  if (config.subscription.enabled && !config.subscription.url.trim()) {
    issues.push({ field: "subscription.url", level: "error", message: "已启用订阅，但订阅地址为空" });
  }
  if (config.engine.mixedPort === config.engine.controllerPort) {
    issues.push({ field: "engine.mixedPort", level: "error", message: "混合代理端口不能与控制端口相同" });
  }
  if (config.sshProxy.enabled && config.sshProxy.routes.length === 0) {
    issues.push({ field: "sshProxy.routes", level: "warn", message: "SSH 未绑定任何域名/IP，配置不会生效" });
  }
  return issues;
};

const envelope = (): ConfigEnvelope => ({
  config,
  fudanDefaults: { ...defaultConfig().campusVpn, managed: true, protocol: "atrust", server: "vpn.fudan.edu.cn", username: "" },
  secretsPresent: {
    ...Object.fromEntries(
      [...Object.values(SECRET_KEYS), mockTongjiPasswordKey, campusPasswordKey(config.campusVpn)].map((key) => [
        key,
        mockSavedSecrets.has(key),
      ]),
    ),
    [campusSessionKey(config.campusVpn)]: mockAtrustSessionCached,
  },
  validation: validation(),
  paths: {
    dataDir: "~/Library/Application Support/app.labvpn.desktop",
    configFile: "~/Library/Application Support/app.labvpn.desktop/config.json",
    coreDir: "~/Library/Application Support/app.labvpn.desktop/core",
    helperWorkdir: "~/Library/Application Support/app.labvpn.desktop/helper",
    logsDir: "~/Library/Application Support/app.labvpn.desktop/logs",
    binDir: "~/Library/Application Support/app.labvpn.desktop/bin",
  },
});

function mockTongji(): VpnStatus | null {
  const second = config.tongjiVpn;
  if (!second.enabled || !config.campusVpn.enabled) return null;
  if (rejected && engine.running) return { ...vpn, state: "error", errorKind: "signIn", lastError: "Login rejected" };
  return {
    enabled: true, managed: second.managed, socksPort: second.socksPort,
    state: engine.running ? (second.managed ? "running" : "reusing") : "stopped",
    binaryPath: null, pid: null, message: null, lastError: null, existingInstance: !second.managed,
  };
}

const snapshot = (): AppSnapshot => ({
  config: envelope(),
  engine,
  vpn,
  tongji: mockTongji(),
  campus,
  subscription: subscriptionInfo(),
  core: coreInfo(),
  system: systemInfo(),
  presets,
  logs: logs.slice(-120),
});

const previewYaml = `mixed-port: 7897
allow-lan: false
mode: rule
log-level: info
external-controller: 127.0.0.1:9097
secret: <secret>
dns:
  enable: true
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  nameserver: [223.5.5.5, 119.29.29.29]
  nameserver-policy:
    +.fudan.edu.cn: [202.120.224.26]
tun:
  enable: true
  stack: mixed
  auto-route: true
  dns-hijack: [any:53]
  route-exclude-address: [202.120.224.58/32]
proxies:
  - name: 🏫 校内 VPN
    type: socks5
    server: 127.0.0.1
    port: 11080
  - name: 🖥 SSH-203.0.113.10
    type: ssh
    server: 203.0.113.10
    port: 22
    username: lab
proxy-groups:
  - name: 🎓 校内
    type: select
    proxies: [DIRECT, 🏫 校内 VPN]
  - name: 🚀 代理
    type: select
    use: [sub]
rules:
  - DOMAIN,stuvpn.fudan.edu.cn,DIRECT
  - PROCESS-NAME,fdu-connect,DIRECT
  - RULE-SET,FDUIP,🎓 校内
  - RULE-SET,FDUDomain,🎓 校内
  - DOMAIN-SUFFIX,git.internal.example.com,🐧 SSH 转发
  - RULE-SET,AdBlock,🛑 广告拦截
  - RULE-SET,ProxyServices,🚀 代理
  - RULE-SET,MetaCn,DIRECT
  - RULE-SET,MetaNotCn,🚀 代理
  - RULE-SET,MetaCnIp,DIRECT,no-resolve
  - MATCH,🐟 漏网之鱼`;

const preview = (): PreviewResult => ({
  yaml: previewYaml,
  warnings: ["已预制全面分流：AI 与常见国外服务立即走订阅。MetaCubeX 规则集每日从镜像更新，不依赖 geosite.dat", "检测到校园网：已跳过 VPN，校内流量直连"],
  stats: { proxyCount: 2, groupCount: 6, providerCount: 5, ruleCount: 28, tunEnabled: true },
  rules: [
    "DOMAIN,stuvpn.fudan.edu.cn,DIRECT",
    "IP-CIDR,202.120.224.58/32,DIRECT,no-resolve",
    "PROCESS-NAME,fdu-connect,DIRECT",
    "PROCESS-NAME,mihomo,DIRECT",
    "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
    "RULE-SET,LAN,DIRECT",
    "IP-CIDR,192.168.1.0/24,DIRECT,no-resolve",
    "RULE-SET,FDUIP,🎓 校内",
    "RULE-SET,FDUDomain,🎓 校内",
    "DOMAIN-SUFFIX,cc98.org,🎓 校内",
    "DOMAIN-SUFFIX,git.internal.example.com,🐧 SSH 转发",
    "IP-CIDR,10.8.0.0/24,🐧 SSH 转发,no-resolve",
    "DOMAIN-SUFFIX,openai.com,🚀 代理",
    "DOMAIN-SUFFIX,github.com,🚀 代理",
    "RULE-SET,AdBlock,🛑 广告拦截",
    "RULE-SET,ProxyServices,🚀 代理",
    "RULE-SET,MetaNotCn,🚀 代理",
    "RULE-SET,MetaCnIp,DIRECT,no-resolve",
    "MATCH,🐟 漏网之鱼",
  ],
});

function outcome(ok: boolean): ConnectOutcome {
  return {
    engine,
    vpn,
    tongji: mockTongji(),
    campus,
    mode: engine.mode ?? "tun",
    warnings: ok ? [] : ["校内 VPN 启动失败（演示数据）"],
  };
}

function operation(message: string): OperationResult {
  return { ok: true, message, detail: null };
}

const trafficEngine = (): ProxyGroupInfo[] => proxyGroups().filter((group) => group.kind === "Selector");

/** Mock 命令分发。 */
function mockAiExposure(range: string): AiExposureData {
  const now = Math.floor(Date.now() / 1000);
  const hour = 3600;
  const definitions: Record<
    string,
    { node: string | null; hoursAgo: number; host: string }[]
  > = {
    "chatgpt.com": [
      { node: "Test node A", hoursAgo: 20, host: "chatgpt.com" },
      { node: "Test node B", hoursAgo: 8, host: "chatgpt.com" },
      { node: "Test node B", hoursAgo: 7.975, host: "chatgpt.com" },
      { node: "DIRECT", hoursAgo: 3, host: "chatgpt.com" },
    ],
    "openai.com": [
      { node: "Test node A", hoursAgo: 18, host: "api.openai.com" },
      { node: null, hoursAgo: 6, host: "platform.openai.com" },
    ],
    "claude.ai": [{ node: "Test node B", hoursAgo: 12, host: "claude.ai" }],
    "anthropic.com": [{ node: "Test node B", hoursAgo: 11, host: "anthropic.com" }],
    "gemini.google.com": [],
  };
  const series: AiDomainSeries[] = Object.entries(definitions).map(([domain, entries]) => {
    const records = entries
      .map((entry) => ({
        ts: now - entry.hoursAgo * hour,
        node: entry.node,
        host: entry.host,
      }))
      .sort((a, b) => a.ts - b.ts);
    const segments: AiDomainSeries["segments"] = [];
    for (const record of records) {
      const last = segments[segments.length - 1];
      if (last && last.node === record.node && record.ts - last.lastTs <= 120) {
        last.lastTs = record.ts;
        last.count += 1;
      } else {
        segments.push({
          node: record.node,
          firstTs: record.ts,
          lastTs: record.ts,
          count: 1,
        });
      }
    }
    return { domain, records: [...records].reverse(), segments };
  });
  return {
    range,
    domains: Object.keys(definitions),
    series,
    updatedAt: new Date().toISOString(),
  };
}

function mockAnalytics(range: string): AnalyticsData {
  const now = Math.floor(Date.now() / 1000);
  const hourly = range === "24h";
  const count = hourly ? 24 : range === "7d" ? 7 : 30;
  const step = hourly ? 3600 : 86_400;
  const start = now - (count - 1) * step;
  const bucket = (ts: number, i: number) => {
    const base = 1_800_000 + ((i * 917_311) % 3_400_000);
    const school = { up: Math.round(base * 0.05), down: Math.round(base * 0.18) };
    const overseas = { up: Math.round(base * 0.22), down: Math.round(base * 1.1) };
    const direct = { up: Math.round(base * 0.12), down: Math.round(base * 0.66) };
    const ssh = { up: Math.round(base * 0.01), down: Math.round(base * 0.05) };
    const other = { up: 0, down: 0 };
    const ai = { up: Math.round(overseas.up * 0.2), down: Math.round(overseas.down * 0.25) };
    return { ts, school, overseas, direct, ssh, other, ai };
  };
  const buckets = Array.from({ length: count }, (_, i) => bucket(start + i * step, i));
  const totals = buckets.reduce(
    (acc, item) => {
      for (const key of ["school", "overseas", "direct", "ssh", "other", "ai"] as const) {
        acc[key].up += item[key].up;
        acc[key].down += item[key].down;
      }
      return acc;
    },
    {
      school: { up: 0, down: 0 },
      overseas: { up: 0, down: 0 },
      direct: { up: 0, down: 0 },
      ssh: { up: 0, down: 0 },
      other: { up: 0, down: 0 },
      ai: { up: 0, down: 0 },
    },
  );
  const egress: EgressSampleDto[] = Array.from({ length: hourly ? 8 : 12 }, (_, i) => {
    const ts = now - (hourly ? 3600 : 86_400) * (hourly ? 3 : 1) * (i + 1);
    return {
      ts: Math.floor(ts),
      route: i % 2 === 0 ? "proxy" : "direct",
      ip: i % 2 === 0 ? `203.0.113.${20 + (i % 5)}` : `10.188.1.${100 + (i % 10)}`,
    } satisfies EgressSampleDto;
  }).reverse();
  const campus = Array.from({ length: hourly ? 6 : 10 }, (_, i) => ({
    ts: now - (i + 1) * (hourly ? 4 * 3600 : 86_400),
    onCampus: i % 3 !== 0,
  })).reverse();
  return {
    range,
    granularity: hourly ? "hour" : "day",
    totals,
    buckets,
    egress,
    campus,
    aiDomains: ["chatgpt.com", "openai.com", "claude.ai", "anthropic.com", "gemini.google.com"],
    updatedAt: new Date().toISOString(),
  };
}

export async function mockInvoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> {
  const request = generation;
  const testTicket = testGeneration;
  if (["cancel_node_test", "start_engine", "stop_engine", "restart_engine", "apply_config",
    "import_subscription", "select_subscription", "delete_subscription", "refresh_subscription", "reset_config"].includes(cmd)) {
    // 已排队但还未开始的测速也必须失效。
    testGeneration++;
    stopMockTest();
  }
  if (cmd === "stop_engine" || cmd === "restart_engine") {
    generation++;
  }
  await delay(cmd === "stop_engine" ? 320 : 90);
  if (scene === "legacy" && ["get_subscription_nodes", "test_subscription_nodes", "select_node_auto", "repair_ports"].includes(cmd)) {
    throw new Error("Command " + cmd + " not found");
  }
  switch (cmd) {
    case "check_update": {
      // 浏览器预览：固定返回一个可更新版本，便于走查更新弹窗与设置页。
      return {
        current: APP_VERSION,
        latest: APP_VERSION,
        hasUpdate: false,
        releaseUrl: `https://github.com/echo-edai/LabVPN-client/releases/tag/v${APP_VERSION}`,
        releaseName: `LabVPN v${APP_VERSION}（预览 Mock）`,
        notes: "## 浏览器预览 Mock\n\n- 版本号与配置清单保持单源同步",
        publishedAt: now(),
        prerelease: false,
        downloadUrl: null,
        assetName: null,
        assetSize: null,
      } satisfies UpdateInfo;
    }
    case "download_update": {
      return { ok: true, message: "预览模式：已模拟下载安装包", detail: null };
    }
    case "skip_update_version": {
      config.update.skippedVersion = String(args?.version ?? "");
      return envelope();
    }
    case "get_snapshot": {
      if (scene === "init-error") throw new Error("Snapshot unavailable");
      const result = structuredClone(snapshot());
      if (scene === "legacy") {
        Reflect.deleteProperty(result.config, "fudanDefaults");
        for (const key of ["update", "nodeSelection", "tongjiVpn"]) Reflect.deleteProperty(result.config.config, key);
      }
      return result;
    }
    case "get_config":
      return structuredClone(envelope());
    case "save_config": {
      const incoming = (args?.config ?? config) as AppConfig;
      config = { ...incoming };
      const secrets = (args?.secrets ?? {}) as Record<string, string>;
      for (const [key, value] of Object.entries(secrets)) {
        if (!value) continue;
        mockSavedSecrets.add(key);
        pushLog("info", "config", `密钥已更新：${key}`);
      }
      pushLog("info", "config", "配置已保存");
      emitMock(EVENTS.configChanged, null);
      return structuredClone(envelope());
    }
    case "save_and_apply":
      return envelope();
    case "reset_config": {
      config = defaultConfig();
      clearProfile();
      clearSubscription();
      return envelope();
    }
    case "export_config":
      return JSON.stringify(config, (key, value) => key === "url" && value ? "***" : value, 2);
    case "import_config": {
      const json = String(args?.json ?? "{}");
      config = JSON.parse(json) as AppConfig;
      return envelope();
    }
    case "validate_config": {
      config = (args?.config ?? config) as AppConfig;
      return validation();
    }
    case "preview_config":
      return preview();
    case "get_presets":
      return presets;
    case "preview_rule_import":
      return {
        profile: {
          name: String(args?.fileName ?? "lazy_group (Johnshall)"),
          entries: [{ outlet: "proxy", matchers: ["DOMAIN-SUFFIX,example.com"] }],
          fallback: "proxy",
        },
        ruleCount: 1,
        setCount: 0,
        mappings: [{ source: "PROXY", outlet: "proxy" }],
        skipped: [{ reason: "unsupportedRule", count: 1, lines: [4] }],
        samples: ["DOMAIN-SUFFIX,example.com,🚀 代理"],
      } satisfies RuleImportPreview;
    case "imported_rules_status": {
      const saved = config.routing.importedRules ?? null;
      const applied = runningRouting.importedRules ?? null;
      const state = !engine.running ? (saved ? "offline" : "none")
        : saved !== applied ? "pending"
        : !saved ? "none"
        : ["global", "direct"].includes(runningRouting.preset) ? "inactiveMode" : "verified";
      return {
        state,
        conditions: applied?.entries.reduce((sum, entry) => sum + entry.matchers.length, 0) ?? 0,
        providers: applied?.entries.filter((entry) => entry.matchers.length > 1).length ?? 0,
        fallback: applied?.fallback ?? null,
        hits: 0,
      } satisfies ImportedRulesStatus;
    }
    case "validate_rules": {
      const rules = (args?.rules ?? []) as string[];
      const valid = rules.filter((rule) => rule.split(",").length >= 3);
      const invalid = rules.filter((rule) => rule.split(",").length < 3);
      return { valid, invalid, warnings: invalid.map((rule) => `无法解析：${rule}`) } satisfies RuleValidation;
    }
    case "diagnose_target": {
      const input = String(args?.input ?? "");
      const lower = input.toLowerCase();
      let matched = "MATCH,🐟 漏网之鱼";
      let outbound: string = GROUP.final;
      const notes: string[] = ["离线模拟：GEOIP/GEOSITE 规则需由内核最终判定"];
      if (config.tongjiVpn.enabled && (lower === "vpn.tongji.cn" || lower === "vpn.fudan.edu.cn")) {
        matched = `DOMAIN,${lower},DIRECT`;
        outbound = "DIRECT";
      } else if (config.tongjiVpn.enabled && (lower === "tongji.edu.cn" || lower.endsWith(".tongji.edu.cn"))) {
        matched = `DOMAIN-SUFFIX,tongji.edu.cn,${GROUP.tongji}`;
        outbound = GROUP.tongji;
      } else if (lower.includes("fudan.edu.cn") || lower.endsWith(".cn") === false) {
        if (lower.includes("fudan.edu.cn")) {
          matched = "RULE-SET,FDUDomain (DOMAIN-SUFFIX,fudan.edu.cn)";
          outbound = GROUP.campus;
        } else if (lower.startsWith("10.")) {
          matched = "RULE-SET,FDUIP (IP-CIDR,10.0.0.0/8)";
          outbound = GROUP.campus;
        } else if (lower.includes("openai.com") || lower.includes("github.com")) {
          matched = "DOMAIN-SUFFIX," + lower + ",🚀 代理";
          outbound = GROUP.proxy;
        } else if (lower.includes("git.internal")) {
          matched = "DOMAIN-SUFFIX,git.internal.example.com,🐧 SSH 转发";
          outbound = GROUP.ssh;
        }
      }
      return {
        input,
        matched: true,
        rule: matched,
        outbound,
        notes,
        live: engine.running ? liveRouteOf(lower, matched, outbound) : null,
      } satisfies DiagnosticsResult;
    }
    case "live_hits":
      return engine.running ? liveHits : [];
    case "start_engine":
    case "restart_engine":
    case "apply_config": {
      if (cmd === "apply_config" && !engine.running) return null;
      const run = cmd === "restart_engine" ? request + 1 : request;
      if (run !== generation) throw { code: "cancelled", message: "cancelled" };
      engine = { ...engine, running: false, state: "starting", lastError: null };
      emitMock(EVENTS.engineStatus, engine);
      await delay(1500);
      if (run !== generation) throw { code: "cancelled", message: "cancelled" };
      if (startFailure) {
        const code = startFailure;
        startFailure = null;
        engine = { ...engine, state: "error", lastError: "Preview failure" };
        throw { code, message: engine.lastError };
      }
      if (portBusy) {
        engine = { ...engine, state: "error", lastError: "Port 7897 already in use" };
        throw { code: "port", message: engine.lastError };
      }
      if (query.get("fault") === "move") {
        config.campusVpn = { ...config.campusVpn, socksPort: 12345 };
        config.engine = { ...config.engine, controllerPort: 12346 };
      }
      config.ui.setupCompleted = true;
      emitMock(EVENTS.configChanged, null);
      runningRouting = config.routing;
      const tun = config.engine.tun.enabled;
      if (tun && query.get("os") === "windows") helperRunning = true;
      engine = { ...engine, state: "running", running: true, mode: tun ? "tun" : "systemProxy",
        tunEnabled: tun, helperMode: tun, startedAt: now(), pid: 51234, mixedPort: config.engine.mixedPort };
      const primary = config.campusVpn;
      if (primary.managed && primary.protocol === "atrust") mockAtrustSessionCached = true;
      rejected = false;
      vpn = { ...vpn, state: primary.enabled ? "running" : "disabled", enabled: primary.enabled,
        managed: primary.managed, errorKind: null, lastError: null, message: null };
      emitMock(EVENTS.engineStatus, engine);
      emitMock(EVENTS.vpnStatus, vpn);
      emitMock(EVENTS.tongjiStatus, mockTongji());
      return outcome(true);
    }
    case "stop_engine": {
      if (query.get("os") === "windows") helperRunning = false;
      engine = { ...engine, state: "idle", running: false, mode: null, pid: null, startedAt: null, lastError: null };
      vpn = { ...vpn, state: "stopped", lastError: null, errorKind: null, message: null, pid: null };
      emitMock(EVENTS.engineStatus, engine);
      emitMock(EVENTS.vpnStatus, vpn);
      emitMock(EVENTS.tongjiStatus, mockTongji());
      return engine;
    }
    case "repair_ports":
      portBusy = false;
      config.engine = { ...config.engine, mixedPort: 7898 };
      emitMock(EVENTS.configChanged, null);
      return operation("OK");
    case "get_subscription_nodes":
      return mockNodes(config, engine.running);
    case "test_subscription_nodes":
      if (testTicket !== testGeneration) return mockNodes(config, engine.running);
      return mockTest(config, engine.running, args?.names as string[] | undefined);
    case "cancel_node_test":
      stopMockTest();
      return;
    case "select_node_auto":
      config.nodeSelection = { ...config.nodeSelection, mode: "auto", selected: null };
      emitMock(EVENTS.configChanged, null);
      emitMock(EVENTS.proxySelected, null);
      return operation("OK");
    case "engine_status":
      return engine;
    case "get_proxy_groups":
      return engine.running ? trafficEngine() : [];
    case "get_ai_exposure": {
      return mockAiExposure(String(args?.range ?? "24h"));
    }
    case "get_analytics": {
      const range = String(args?.range ?? "24h");
      return mockAnalytics(range);
    }
    case "set_ai_domains": {
      const domains = (args?.domains as string[] | undefined) ?? [];
      pushLog("info", "analytics", `AI 平台域名已更新：${domains.length} 个`);
      return domains;
    }
    case "get_node_candidates":
      return ["🇭🇰 香港 01", "🇯🇵 日本 02", "🇺🇸 美国 03", "🇸🇬 新加坡 04"];
    case "select_node": {
      const name = String(args?.name ?? "");
      config.nodeSelection = { ...config.nodeSelection, selected: name, mode: "manual" };
      emitMock(EVENTS.configChanged, null);
      emitMock(EVENTS.proxySelected, null);
      if (failOnSwitch) {
        failOnSwitch = false;
        setTimeout(() => { if (engine.running) mockFailure("exited"); }, 1200);
      }
      pushLog("info", "engine", `代理节点已固定为：${name}`);
      return operation(`已固定节点 ${name}`);
    }
    case "select_proxy": {
      const group = String(args?.group ?? "");
      const name = String(args?.name ?? "");
      pushLog("info", "engine", `切换代理组：${group} -> ${name}`);
      return operation(`已切换到 ${name}`);
    }
    case "test_proxy_delay":
      return 42;
    case "get_campus_status":
    case "refresh_campus": {
      campus = campusStatus();
      return campus;
    }
    case "set_campus_override": {
      const value = args?.value as boolean | null;
      campus = {
        ...campusStatus(),
        onCampus: value ?? true,
        manualOverride: value,
        confidence: value === null ? 0.86 : 1,
      };
      return campus;
    }
    case "campus_override":
      return campus.manualOverride;
    case "detect_campus_now":
      return operation("已刷新校园网状态");
    case "import_subscription": {
      if (failImport) {
        failImport = false;
        throw new Error("Subscription request timed out");
      }
      const request = (args?.request ?? {}) as { url?: string; name?: string };
      const url = (request.url ?? config.subscription.url).trim();
      if (!/^(https?:\/\/[^/\s]+|file:\/\/\/.+)/i.test(url)) throw new Error("Invalid URL");
      const name = request.name?.trim() || config.subscription.name || translate(config.ui.language, "mock.default");
      const existing = (config.subscription.profiles ?? []).find((p) => p.url.trim() === url);
      const id = existing?.id ?? `sub-${Math.abs([...url].reduce((a, c) => (a * 31 + c.charCodeAt(0)) | 0, 7))}`;
      const nextProfile = {
        id,
        name,
        url,
        proxyCount: 68,
        lastUpdated: now(),
        traffic: config.subscription.traffic,
      };
      const profiles = existing
        ? (config.subscription.profiles ?? []).map((p) => (p.id === id ? nextProfile : p))
        : [...(config.subscription.profiles ?? []), nextProfile];
      config.subscription = {
        ...config.subscription,
        url,
        name,
        activeId: id,
        profiles,
        enabled: true,
        lastUpdated: now(),
        proxyCount: 68,
      };
      pushLog("info", "subscription", "订阅已导入：68 个节点");
      subscriptionChanged();
      return subscriptionInfo();
    }
    case "add_subscription": {
      const url = String(args?.url ?? "").trim();
      const name = String(args?.name ?? "").trim() || translate(config.ui.language, "mock.default");
      const id = `sub-${Math.abs([...url].reduce((a, c) => (a * 31 + c.charCodeAt(0)) | 0, 7))}`;
      const profiles = [...(config.subscription.profiles ?? [])];
      if (!profiles.some((p) => p.url.trim() === url)) {
        profiles.push({ id, name, url, proxyCount: null, lastUpdated: null, traffic: null });
      }
      config.subscription = {
        ...config.subscription,
        profiles,
        ...(config.subscription.url ? {} : { activeId: id, url, name, enabled: true }),
      };
      return envelope();
    }
    case "select_subscription": {
      const id = String(args?.id ?? "");
      const target = (config.subscription.profiles ?? []).find((p) => p.id === id);
      if (target) {
        config.subscription = {
          ...config.subscription,
          activeId: target.id,
          url: target.url,
          name: target.name,
          enabled: true,
          proxyCount: target.proxyCount ?? 68,
          lastUpdated: target.lastUpdated,
          traffic: target.traffic,
        };
      }
      subscriptionChanged();
      return subscriptionInfo();
    }
    case "delete_subscription": {
      const id = String(args?.id ?? "");
      const remaining = (config.subscription.profiles ?? []).filter((p) => p.id !== id);
      const next = config.subscription.activeId === id ? remaining[0] : (config.subscription.profiles ?? []).find((p) => p.id === config.subscription.activeId);
      config.subscription = {
        ...config.subscription,
        profiles: remaining,
        activeId: next?.id ?? null,
        url: next?.url ?? "",
        name: next?.name ?? translate(config.ui.language, "mock.default"),
        enabled: Boolean(next),
        proxyCount: next?.proxyCount ?? null,
        lastUpdated: next?.lastUpdated ?? null,
        traffic: next?.traffic ?? null,
      };
      subscriptionChanged();
      return envelope();
    }
    case "test_subscription":
      return { ...subscriptionInfo(), proxyCount: 68 };
    case "refresh_subscription": {
      config.subscription.lastUpdated = now();
      config.subscription.proxyCount ||= 68;
      pushLog("info", "subscription", "订阅已刷新：68 个节点");
      subscriptionChanged();
      return subscriptionInfo();
    }
    case "get_subscription":
      return subscriptionInfo();
    case "detect_vpn_binary":
      return {
        binaryPath: "/Users/lab/LocalDocuments/fdu-connect/fdu-connect",
        socksPort: null,
        running: false,
        serviceLabel: "com.fdu-connect",
      } satisfies ExistingVpn;
    case "start_vpn":
      vpn = { ...vpn, state: "running", message: "校内 VPN 已连接" };
      return vpn;
    case "stop_vpn":
      vpn = { ...vpn, state: "stopped", message: null };
      return vpn;
    case "vpn_status":
      return vpn;
    case "answer_vpn_auth":
      return undefined;
    case "clear_vpn_session": {
      mockAtrustSessionCached = false;
      pushLog("info", "vpn", "已清除保存的 aTrust 登录态");
      return envelope();
    }
    case "analyze_vpn_logs": {
      return {
        totalLines: 120,
        sessions: 1,
        keepaliveOk: 24,
        keepaliveFail: 0,
        successRate: 100,
        reauthEvents: 0,
        socksRetries: 0,
        dialErrors: 0,
        connectionResets: 0,
        tunnelResets: 0,
        failureWindows: [],
        topErrors: [],
        findings: ["浏览器预览模式：当前展示示例 VPN 连接分析"],
      } satisfies VpnLogAnalysis;
    }
    case "test_vpn_connection": {
      await delay(500);
      if (request !== generation) throw new Error("cancelled");
      if (args?.tongji && !rejected) return { ok: true, message: "OK", logLines: [] };
      if (args?.tongji) {
        return { ok: false, message: "浏览器预览不连接同济 VPN / Use the desktop app to test Tongji VPN", logLines: [] };
      }
      if (!config.campusVpn.managed) {
        return { ok: false, message: "浏览器预览不能访问本机 SOCKS5 / Browser preview cannot check the local SOCKS5 port", logLines: [] };
      }
      if (config.campusVpn.protocol === "atrust") {
        mockAtrustSessionCached = true;
      }
      if (config.campusVpn.protocol === "motionpro") {
        return {
          ok: true,
          message: "登录成功，SOCKS5 就绪 / Signed in and SOCKS5 is ready",
          logLines: [
            "SOCKS5 server listening on 127.0.0.1:11181",
            "VPN client started",
            "MotionPro tunnel ready: address 198.51.100.26",
            "VPN protocol: motionpro",
          ],
        } satisfies VpnTestResult;
      }
      return {
        ok: true,
        message: "登录成功：账号密码有效，VPN 服务可用",
        logLines: [
          "Start FDU Connect v0.9.0",
          "VPN server version: M7.6.8R2",
          "SOCKS5 server listening on 127.0.0.1:11181",
          "KeepAlive: OK",
        ],
      } satisfies VpnTestResult;
    }
    case "test_ssh": {
      await delay(400);
      return { ok: true, message: "TCP 连接成功（SSH 端口可达）", elapsedMs: 38 } satisfies SshTestResult;
    }
    case "inspect_environment":
      return {
        checkedAt: new Date().toISOString(),
        startupReady: true,
        connectionRequested: engine.running,
        coreRunning: engine.running,
        coreAlive: engine.running,
        corePid: engine.pid,
        vpnState: vpn.state,
        vpnPid: vpn.pid,
        proxyLeasePending: false,
        autostart: config.ui.autoLaunch,
        canDisableStartup: false,
        proxies: [],
        proxySettings: ["Preview: system settings are not read"],
        startupItems: [],
        environmentKeys: [],
        warnings: [],
        checks: args?.testNetwork
          ? [
              { name: "systemRoute", ok: null, elapsedMs: 0, detail: "Browser preview: no real network check" },
              { name: "mixedProxy", ok: null, elapsedMs: 0, detail: "Browser preview: no real proxy check" },
            ]
          : [],
      };
    case "open_startup_settings":
      return operation("Preview: system settings are not opened");
    case "disable_proxy_startup":
      return operation("Preview: startup services are not changed");
    case "get_system_info":
      return systemInfo();
    case "install_helper":
      installed = helperRunning = true;
      serviceVersion = APP_VERSION;
      pushLog("info", "helper", "特权 helper 已安装并启动");
      return operation("特权 helper 安装请求已提交（如弹出系统授权请确认）");
    case "uninstall_helper":
      installed = helperRunning = false;
      return operation("helper 卸载请求已提交");
    case "set_system_proxy":
      return operation(args?.enabled ? "系统代理已开启" : "系统代理已关闭");
    case "get_autostart":
      return config.ui.autoLaunch;
    case "set_autostart":
      config = { ...config, ui: { ...config.ui, autoLaunch: Boolean(args?.enabled) } };
      return operation(args?.enabled ? "已开启开机自启" : "已关闭开机自启");
    case "get_logs":
      return logs.slice(-Number(args?.limit ?? 200));
    case "clear_logs":
      logs = [];
      return operation("日志已清空（文件保留）");
    case "open_path":
      return operation("已打开");
    case "export_diagnostics":
      return {
        ok: true,
        message: "诊断包已导出",
        detail: "~/Library/Application Support/app.labvpn.desktop/logs/diagnostics-demo.json",
      } satisfies OperationResult;
    case "sync_subscription":
      return operation("订阅已更新：68 个节点");
    default:
      throw new Error(`Mock 未实现的命令：${cmd}`);
  }
}

/** Mock 模式下的伪造流量（用于图表展示）。 */
export function mockTrafficPoint(previous?: TrafficPoint): TrafficPoint {
  const up = Math.round(20_000 + Math.random() * 90_000);
  const down = Math.round(180_000 + Math.random() * 1_300_000);
  return {
    up,
    down,
    upTotal: (previous?.upTotal ?? 0) + up,
    downTotal: (previous?.downTotal ?? 0) + down,
    ts: new Date().toTimeString().slice(0, 8),
  };
}
