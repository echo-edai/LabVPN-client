/**
 * 与 Rust 侧 DTO 一一对应的类型定义。
 * 修改时请同步 `apps/desktop/src-tauri/src/dto.rs` 与 `crates/labvpn-core/src/config.rs`。
 */

export type ThemeMode = "system" | "light" | "dark";
export type ThemePreset = "watermelon" | "claude" | "cobalt" | "emerald" | "violet" | "mono";
export type Language = "zh-CN" | "en-US" | "zh-cn" | "en-us";

export interface SavedSubscription {
  id: string;
  name: string;
  url: string;
  proxyCount: number | null;
  lastUpdated: string | null;
  traffic: TrafficInfo | null;
}

export interface TrafficInfo {
  upload: number;
  download: number;
  total: number;
  expire: number | null;
}

export type SubscriptionFetchMode = "auto" | "direct" | "systemProxy" | "custom";

export interface SubscriptionConfig {
  enabled: boolean;
  url: string;
  name: string;
  activeId?: string | null;
  profiles?: SavedSubscription[];
  updateIntervalHours: number;
  userAgent: string;
  useRemoteProvider: boolean;
  lastUpdated: string | null;
  traffic: TrafficInfo | null;
  proxyCount: number | null;
  fetchMode: SubscriptionFetchMode;
  fetchProxy: string | null;
}

export type ProbeProtocol = "tcp" | "udpDns" | "icmp";

export interface ProbeTarget {
  name: string;
  host: string;
  port: number;
  protocol: ProbeProtocol;
  weight: number;
  timeoutMs: number;
}

export type PortForwardProtocol = "tcp" | "udp";

export interface CampusPortForward {
  protocol: PortForwardProtocol;
  bindAddress: string;
  remoteAddress: string;
}

export type CampusVpnProtocol = "easyconnect" | "atrust" | "motionpro";

export type VpnAuthKind = "sms" | "totp" | "radius" | "device";

export interface VpnAuthPrompt {
  id: string;
  kind: VpnAuthKind;
  message?: string;
}

export interface CampusVpnConfig {
  enabled: boolean;
  managed: boolean;
  protocol: CampusVpnProtocol;
  loginDomain: string;
  username: string;
  passwordRef: string | null;
  totpSecretRef: string | null;
  server: string;
  port: number;
  serverIpOverride: string | null;
  socksPort: number;
  binaryPath: string | null;
  extraArgs: string[];
  autoDetectCampus: boolean;
  skipWhenOnCampus: boolean;
  probeTargets: ProbeTarget[];
  campusCidrs: string[];
  customProxyDomains: string[];
  /** 校园 VPN 默认路由：交给校内 VPN 的流量全部经 RVPN 隧道 */
  proxyAll: boolean;
  disableFduConfig: boolean;
  disableFduDns: boolean;
  /** TCP KeepAlive 探测终点 IP（默认 223.5.5.5） */
  keepaliveHost: string;
  /** TCP KeepAlive 探测端口（53 = TCP DNS） */
  keepalivePort: number;
  /** 可选的一条校内端口转发 */
  portForwarding: CampusPortForward | null;
}

export type SshAuthType = "password" | "privateKey";

export interface SshRoute {
  value: string;
}

export interface SshProxyConfig {
  enabled: boolean;
  host: string;
  port: number;
  username: string;
  auth: SshAuthType;
  passwordRef: string | null;
  privateKeyPath: string | null;
  privateKeyPassphraseRef: string | null;
  hostKeys: string[];
  routes: SshRoute[];
}

export type RoutingPreset = "smart" | "minimal" | "strict" | "global" | "direct";

export interface DnsConfig {
  fakeIp: boolean;
  nameservers: string[];
  proxyServerNameservers: string[];
  campusDns: string;
  fakeIpFilterExtra: string[];
}

export interface RoutingConfig {
  preset: RoutingPreset;
  customRules: string[];
  customRulesHighPriority: boolean;
  importedRules?: ImportedRuleProfile | null;
  adblock: boolean;
  geoRules: boolean;
  enhancedRules: boolean;
  dns: DnsConfig;
  extraCampusDomains: string[];
}

export type RuleOutlet = "proxy" | "direct" | "reject" | "campus" | "ssh";

export interface ImportedRuleProfile {
  name: string;
  entries: { outlet: RuleOutlet; matchers: string[] }[];
  fallback: RuleOutlet | null;
}

export type RuleImportIssue =
  | "unsupportedRule"
  | "invalidRule"
  | "unknownOutlet"
  | "remoteSkipped"
  | "emptyRuleSet"
  | "afterFallback";

export interface RuleImportPreview {
  profile: ImportedRuleProfile | null;
  ruleCount: number;
  setCount: number;
  mappings: { source: string; outlet: RuleOutlet | null }[];
  skipped: { reason: RuleImportIssue; count: number; lines: number[] }[];
  samples: string[];
}

export interface ImportedRulesStatus {
  state: "none" | "offline" | "pending" | "verified" | "partial" | "inactiveMode" | "mismatch" | "unavailable";
  conditions: number;
  providers: number;
  fallback: RuleOutlet | null;
  hits: number;
}

export interface AnalyticsConfig {
  enabled: boolean;
  sampleIntervalSeconds: number;
  egressIntervalSeconds: number;
  retentionDays: number;
  aiDomains: string[];
}

export interface CategoryBytes {
  up: number;
  down: number;
}

export interface CategoryTotals {
  school: CategoryBytes;
  overseas: CategoryBytes;
  direct: CategoryBytes;
  ssh: CategoryBytes;
  other: CategoryBytes;
  ai: CategoryBytes;
}

export interface TrafficBucketDto extends CategoryTotals {
  ts: number;
}

export interface EgressSampleDto {
  ts: number;
  route: "direct" | "proxy" | string;
  ip: string;
}

export interface CampusPointDto {
  ts: number;
  onCampus: boolean;
}

export interface AnalyticsData {
  range: string;
  granularity: "hour" | "day" | string;
  totals: CategoryTotals;
  buckets: TrafficBucketDto[];
  egress: EgressSampleDto[];
  campus: CampusPointDto[];
  aiDomains: string[];
  updatedAt: string;
}

export interface AiExposureRecord {
  ts: number;
  node: string | null;
  host: string;
}

export interface AiRouteSegment {
  node: string | null;
  firstTs: number;
  lastTs: number;
  count: number;
}

export interface AiDomainSeries {
  domain: string;
  records: AiExposureRecord[];
  segments: AiRouteSegment[];
}

export interface AiExposureData {
  range: string;
  domains: string[];
  series: AiDomainSeries[];
  updatedAt: string;
}

export type NodeSelectionMode = "auto" | "manual";

export interface NodeSelectionConfig {
  mode: NodeSelectionMode;
  selected: string | null;
  testUrl: string;
  intervalSeconds: number;
  toleranceMs: number;
}

export type TunStack = "system" | "gvisor" | "mixed";

export interface TunConfig {
  enabled: boolean;
  stack: TunStack;
  mtu: number;
  dnsHijack: boolean;
  strictRoute: boolean;
  routeExcludeExtra: string[];
}

export interface EngineConfig {
  mixedPort: number;
  controllerPort: number;
  controllerSecretRef: string;
  tun: TunConfig;
  systemProxy: boolean;
  allowLan: boolean;
  ipv6: boolean;
  logLevel: string;
  connectOnLaunch: boolean;
  /** 连接前自动关闭本机其他代理程序 */
  closeOtherProxies: boolean;
}

export interface UiConfig {
  theme: ThemeMode;
  themePreset?: ThemePreset;
  language: Language;
  tray: boolean;
  autoLaunch: boolean;
  setupCompleted: boolean;
  setupStep: number;
  trafficGraph: boolean;
}

export interface UpdateConfig {
  /** 启动时自动检查更新 */
  autoCheck: boolean;
  /** 用户选择「忽略此版本」的版本号 */
  skippedVersion: string | null;
}

/** 一次更新检查的结果。 */
export interface UpdateInfo {
  current: string;
  latest: string;
  hasUpdate: boolean;
  releaseUrl: string;
  releaseName: string | null;
  notes: string | null;
  publishedAt: string | null;
  prerelease: boolean;
  downloadUrl: string | null;
  assetName: string | null;
  assetSize: number | null;
}

export interface AppConfig {
  version: number;
  subscription: SubscriptionConfig;
  campusVpn: CampusVpnConfig;
  tongjiVpn: {
    enabled: boolean;
    managed: boolean;
    username: string;
    socksPort: number;
    domains: string[];
  };
  sshProxy: SshProxyConfig;
  nodeSelection: NodeSelectionConfig;
  analytics: AnalyticsConfig;
  routing: RoutingConfig;
  engine: EngineConfig;
  ui: UiConfig;
  update: UpdateConfig;
}

export interface ValidationIssue {
  field: string;
  level: "error" | "warn";
  message: string;
}

export interface PathsInfo {
  dataDir: string;
  configFile: string;
  coreDir: string;
  helperWorkdir: string;
  logsDir: string;
  binDir: string;
}

export interface ConfigEnvelope {
  config: AppConfig;
  fudanDefaults: CampusVpnConfig;
  secretsPresent: Record<string, boolean>;
  validation: ValidationIssue[];
  paths: PathsInfo;
}

export type EngineState = "idle" | "starting" | "running" | "stopping" | "error";

export interface EngineStatus {
  state: EngineState;
  mode: "tun" | "systemProxy" | null;
  running: boolean;
  tunEnabled: boolean;
  helperMode: boolean;
  mixedPort: number;
  controllerPort: number;
  pid: number | null;
  startedAt: string | null;
  lastError: string | null;
  warnings: string[];
}

export type VpnState = "disabled" | "stopped" | "detecting" | "starting" | "running" | "reusing" | "error";

export interface VpnStatus {
  errorKind?: VpnErrorKind | null;
  enabled: boolean;
  state: VpnState;
  managed: boolean;
  socksPort: number;
  binaryPath: string | null;
  pid: number | null;
  message: string | null;
  lastError: string | null;
  existingInstance: boolean;
}

export type SignalKind = "ipRange" | "tcpProbe" | "dnsProbe" | "pingProbe" | "wifi" | "manual";

export interface CampusSignal {
  kind: SignalKind;
  name: string;
  ok: boolean;
  weight: number;
  reliable: boolean;
  detail: string;
}

export interface CampusStatus {
  onCampus: boolean;
  confidence: number;
  reliable: boolean;
  signals: CampusSignal[];
  checkedAt: string;
  interface: string | null;
  manualOverride: boolean | null;
}

export interface SubscriptionInfo {
  enabled: boolean;
  name: string;
  urlMasked: string;
  proxyCount: number;
  groupCount: number;
  lastUpdated: string | null;
  traffic: TrafficInfo | null;
  warnings: string[];
  format: string | null;
  localOnly: boolean;
  proxyNames: string[];
}

export interface CoreInfo {
  binaryPath: string | null;
  version: string | null;
  source: string;
}

export interface ExistingVpn {
  binaryPath: string | null;
  socksPort: number | null;
  running: boolean;
  serviceLabel: string | null;
}

export interface SystemInfo {
  proxyWarnings?: string[];
  os: string;
  arch: string;
  appVersion: string;
  helperInstalled: boolean;
  helperRunning: boolean;
  helperVersion: string | null;
  defaultInterface: string | null;
  wifiSsid: string | null;
  systemProxyEnabled: boolean;
  existingVpn: ExistingVpn;
  portConflicts: string[];
  campusOverride: boolean | null;
  coreVersion: string | null;
  appUptimeSecs: number;
}

export interface PresetInfo {
  id: RoutingPreset;
  label: string;
  description: string;
  recommended: boolean;
  chinaDirect: boolean;
  adblock: boolean;
}

export interface LogEntry {
  id: number;
  ts: string;
  level: "info" | "warn" | "error" | string;
  source: string;
  message: string;
}

export interface ProxyGroupInfo {
  name: string;
  kind: string;
  now: string | null;
  all: string[];
  delay: number | null;
}

export interface TrafficPoint {
  up: number;
  down: number;
  upTotal: number;
  downTotal: number;
  ts: string;
}

export interface AppSnapshot {
  config: ConfigEnvelope;
  engine: EngineStatus;
  vpn: VpnStatus;
  tongji: VpnStatus | null;
  campus: CampusStatus | null;
  subscription: SubscriptionInfo;
  core: CoreInfo;
  system: SystemInfo;
  presets: PresetInfo[];
  logs: LogEntry[];
}

export interface PreviewResult {
  yaml: string;
  warnings: string[];
  stats: {
    proxyCount: number;
    groupCount: number;
    providerCount: number;
    ruleCount: number;
    tunEnabled: boolean;
  };
  rules: string[];
}

export interface DiagnosticsResult {
  input: string;
  matched: boolean;
  rule: string;
  outbound: string;
  notes: string[];
  /** 测试连接的实际结果；未连接或没有得到结果时为 null */
  live: LiveRoute | null;
}

/** 核心对一条连接的实际分流结果。 */
export interface LiveRoute {
  /** 命中的规则；预设不使用规则时为空 */
  rule: string;
  /** 从规则指向的代理组到实际出口 */
  chain: string[];
  /** 目标没连上的原因 */
  error: string | null;
}

/** 实时命中表的一行：目标、规则和走向都相同的连接合并计数。 */
export interface LiveHit {
  target: string;
  rule: string;
  chain: string[];
  connections: number;
  upload: number;
  download: number;
}

export interface RuleValidation {
  valid: string[];
  invalid: string[];
  warnings: string[];
}

export interface OperationResult {
  ok: boolean;
  message: string;
  detail: string | null;
}

export interface ConnectOutcome {
  engine: EngineStatus;
  vpn: VpnStatus;
  tongji: VpnStatus | null;
  campus: CampusStatus | null;
  mode: string;
  warnings: string[];
}

export interface VpnFailureWindow {
  start: string;
  end: string;
  durationSecs: number;
  keepaliveFail: number;
  dialErrors: number;
}

export interface VpnLogAnalysis {
  totalLines: number;
  sessions: number;
  keepaliveOk: number;
  keepaliveFail: number;
  successRate: number;
  reauthEvents: number;
  socksRetries: number;
  dialErrors: number;
  connectionResets: number;
  tunnelResets: number;
  failureWindows: VpnFailureWindow[];
  topErrors: [string, number][];
  findings: string[];
}

export interface VpnTestResult {
  ok: boolean;
  message: string;
  logLines: string[];
}

export interface SshTestResult {
  ok: boolean;
  message: string;
  elapsedMs: number;
}

export type SecretUpdates = Record<string, string>;

export interface EnvironmentReport {
  checkedAt: string;
  startupReady: boolean;
  connectionRequested: boolean;
  coreRunning: boolean;
  coreAlive: boolean;
  corePid: number | null;
  vpnState: string;
  vpnPid: number | null;
  proxyLeasePending: boolean;
  autostart: boolean;
  canDisableStartup: boolean;
  proxies: string[];
  proxySettings: string[];
  startupItems: { label: string; domain: string; disabled: boolean | null }[];
  environmentKeys: string[];
  warnings: string[];
  checks: { name: string; ok: boolean | null; elapsedMs: number; detail: string }[];
}

export type VpnErrorKind =
  | "reuseUnavailable" | "portBusy" | "signIn" | "cancelled"
  | "timeout" | "network" | "exited" | "unknown";

export type NodeStatus = "unknown" | "testing" | "ok" | "timeout" | "error";

export interface SubscriptionNode {
  name: string;
  protocol: string;
  status: NodeStatus;
  delay: number | null;
  testedAt: string | null;
}

export interface SubscriptionNodes {
  subscriptionId: string | null;
  nodes: SubscriptionNode[];
  notices: string[];
  mode: NodeSelectionMode;
  current: string | null;
  testing: boolean;
  lastTestedAt: string | null;
}

export interface NodeDelayEvent {
  subscriptionId: string | null;
  node: SubscriptionNode;
  done: number;
  total: number;
}
