import {
  ArrowLeft,
  CheckCircle2,
  GlobeLock,
  KeyRound,
  RadioTower,
  ScanSearch,
  ServerCog,
  ShieldCheck,
  Trash2,
  XCircle,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";

import { CampusAdvancedCard } from "@/components/features/CampusAdvancedCard";
import { DualCampusCard } from "@/components/features/DualCampusCard";
import { ConfigTabs } from "@/components/features/ConfigTabs";
import { CampusCard } from "@/components/features/StatusCards";
import { PageHeader } from "@/components/layout/PageHeader";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  Field,
  PasswordInput,
  Row,
  Select,
  Switch,
  TextInput,
} from "@/components/ui";
import { gatewayOf, pingTargetOf, protocolOf, protocolsOf, schoolOf, type School } from "@/lib/campus";
import { campusPasswordKey, campusSessionKey, ROUTES, SECRET_KEYS } from "@/lib/constants";
import { mergeUniqueEntries, parseEntryList } from "@/lib/format";
import type {
  AppConfig,
  CampusPortForward,
  CampusVpnProtocol,
  ExistingVpn,
  ProbeTarget,
  VpnTestResult,
} from "@/lib/types";
import type { MessageKey } from "@/locales";
import { useAppStore } from "@/stores/app";

interface DraftState {
  protocol: CampusVpnProtocol;
  loginDomain: string;
  username: string;
  password: string;
  totp: string;
  server: string;
  port: number;
  serverIpOverride: string;
  socksPort: number;
  managed: boolean;
  binaryPath: string;
  autoDetectCampus: boolean;
  skipWhenOnCampus: boolean;
  proxyAll: boolean;
  extraDomains: string;
  probeTargets: ProbeTarget[];
  campusCidrs: string;
  keepaliveHost: string;
  keepalivePort: number;
  portForwarding: CampusPortForward | null;
}

function looksLikeIpLiteral(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(trimmed)) return true;
  return trimmed.includes(":");
}

function draftFromConfig(config: AppConfig): DraftState {
  return {
    protocol: config.campusVpn.protocol,
    loginDomain: config.campusVpn.loginDomain,
    username: config.campusVpn.username,
    password: "",
    totp: "",
    server: config.campusVpn.server,
    port: config.campusVpn.port,
    serverIpOverride: config.campusVpn.serverIpOverride ?? "",
    socksPort: config.campusVpn.socksPort,
    managed: config.campusVpn.managed,
    binaryPath: config.campusVpn.binaryPath ?? "",
    autoDetectCampus: config.campusVpn.autoDetectCampus,
    skipWhenOnCampus: config.campusVpn.skipWhenOnCampus,
    proxyAll: config.campusVpn.proxyAll,
    extraDomains: mergeUniqueEntries(
      config.routing.extraCampusDomains,
      config.campusVpn.customProxyDomains,
    ).join(", "),
    probeTargets: config.campusVpn.probeTargets,
    campusCidrs: config.campusVpn.campusCidrs.join(", "),
    keepaliveHost: config.campusVpn.keepaliveHost,
    keepalivePort: config.campusVpn.keepalivePort,
    portForwarding: config.campusVpn.portForwarding,
  };
}

/** 账号密码登录时的称呼：旧版用上网账号，MotionPro 用统一身份认证。 */
function accountText(protocol: CampusVpnProtocol) {
  return protocol === "motionpro"
    ? ({
        title: "setupCampus.identityTitle",
        username: "setupCampus.identityAccount",
        placeholder: "setupCampus.identityAccountPlaceholder",
        password: "setupCampus.identityPassword",
        usernameRequired: "setupCampus.identityAccountRequired",
        passwordRequired: "setupCampus.identityPasswordRequired",
      } as const)
    : ({
        title: "setupCampus.account",
        username: "setupCampus.account",
        placeholder: "setupCampus.accountPlaceholder",
        password: "setupCampus.password",
        usernameRequired: "setupCampus.usernameRequired",
        passwordRequired: "setupCampus.passwordRequired",
      } as const);
}

export function SetupCampusVpn() {
  const t = useAppStore((state) => state.t);
  const config = useAppStore((state) => state.config);
  const envelope = useAppStore((state) => state.envelope);
  const patchConfig = useAppStore((state) => state.patchConfig);
  const testVpn = useAppStore((state) => state.testVpn);
  const clearVpnSession = useAppStore((state) => state.clearVpnSession);
  const detectVpnBinary = useAppStore((state) => state.detectVpnBinary);
  const pushToast = useAppStore((state) => state.pushToast);
  const busy = useAppStore((state) => state.busy);
  const navigate = useNavigate();

  const dirtyRef = useRef(false);
  const [draft, setDraft] = useState<DraftState | null>(null);
  const [detected, setDetected] = useState<ExistingVpn | null>(null);
  const [testResult, setTestResult] = useState<VpnTestResult | null>(null);
  const [showValidation, setShowValidation] = useState(false);

  useEffect(() => {
    if (!config) return;
    setDraft((current) => {
      if (current !== null && dirtyRef.current) return current;
      return draftFromConfig(config);
    });
  }, [config]);

  const patchDraft = (patch: Partial<DraftState>) => {
    dirtyRef.current = true;
    setDraft((current) => (current ? { ...current, ...patch } : current));
  };

  const secretsPresent = envelope?.secretsPresent;
  const passwordSavedFor = (current: DraftState) => Boolean(secretsPresent?.[campusPasswordKey(current)]);
  const totpSaved = Boolean(secretsPresent?.[SECRET_KEYS.campusTotp]);
  const sessionCached = draft ? Boolean(secretsPresent?.[campusSessionKey(draft)]) : false;

  const validateDraft = (current: DraftState): string[] => {
    const errors: string[] = [];
    if (current.managed) {
      if (!current.server.trim()) {
        errors.push(t("setupCampus.serverRequired"));
      }
      if (current.protocol !== "atrust") {
        const text = accountText(current.protocol);
        if (!current.username.trim()) {
          errors.push(t(text.usernameRequired));
        }
        if (!passwordSavedFor(current) && !current.password.trim()) {
          errors.push(t(text.passwordRequired));
        }
      }
    }
    return errors;
  };

  const persist = async (
    override?: Partial<DraftState>,
    options?: { quietValidation?: boolean },
  ): Promise<boolean> => {
    if (!draft) return false;
    const next = { ...draft, ...override };
    const errors = validateDraft(next);
    if (errors.length > 0) {
      if (!options?.quietValidation) {
        setShowValidation(true);
        pushToast("error", t("toast.validationFailed"), errors.join("；"));
      }
      return false;
    }

    const secrets: Record<string, string> = {};
    if (next.managed && next.protocol !== "atrust" && next.password.trim()) {
      secrets[campusPasswordKey(next)] = next.password;
    }
    if (next.managed && next.protocol === "easyconnect" && next.totp.trim()) {
      secrets[SECRET_KEYS.campusTotp] = next.totp;
    }
    const extraDomains = parseEntryList(next.extraDomains);
    const campusCidrs = parseEntryList(next.campusCidrs);

    const ok = await patchConfig(
      (latest) => ({
        ...latest,
        campusVpn: {
          ...latest.campusVpn,
          enabled: true,
          protocol: next.protocol,
          loginDomain: next.loginDomain.trim(),
          totpSecretRef:
            next.managed && next.protocol === "easyconnect" && next.totp.trim()
              ? SECRET_KEYS.campusTotp
              : latest.campusVpn.totpSecretRef,
          username: next.username.trim(),
          server: next.server.trim(),
          port: next.port,
          serverIpOverride: next.serverIpOverride.trim() || null,
          socksPort: next.socksPort,
          managed: next.managed,
          binaryPath: next.protocol === "easyconnect" ? next.binaryPath.trim() || null : null,
          autoDetectCampus: next.autoDetectCampus,
          skipWhenOnCampus: next.skipWhenOnCampus,
          proxyAll: next.proxyAll,
          probeTargets: next.probeTargets.filter((target) => target.host.trim()),
          campusCidrs,
          customProxyDomains: extraDomains,
          keepaliveHost: next.keepaliveHost.trim() || "223.5.5.5",
          keepalivePort: next.keepalivePort,
          portForwarding: next.portForwarding
            ? {
                protocol: next.portForwarding.protocol,
                bindAddress: next.portForwarding.bindAddress.trim(),
                remoteAddress: next.portForwarding.remoteAddress.trim(),
              }
            : null,
        },
        routing: {
          ...latest.routing,
          extraCampusDomains: extraDomains,
        },
      }),
      { secrets },
    );
    if (ok) {
      dirtyRef.current = false;
      setShowValidation(false);
      if (Object.keys(secrets).length > 0) {
        setDraft((current) => (current ? { ...current, password: "", totp: "" } : current));
      }
    }
    return ok;
  };

  if (!draft || !config) return null;
  const dual = config.tongjiVpn.enabled && config.campusVpn.enabled;
  const atrust = draft.protocol === "atrust";
  const motionpro = draft.protocol === "motionpro";
  const easyconnect = draft.protocol === "easyconnect";
  const passwordSaved = passwordSavedFor(draft);
  const account = accountText(draft.protocol);
  const school = schoolOf(draft.server);
  const pingTarget = pingTargetOf(school, draft.probeTargets);

  const applyGateway = (patch: Partial<DraftState>) => {
    const nextPatch: Partial<DraftState> = { password: "", totp: "", ...patch };
    patchDraft(nextPatch);
    setDetected(null);
    setTestResult(null);
    setShowValidation(false);
    void persist(nextPatch, { quietValidation: true });
  };

  // 账号、登录域、固定 IP 与端口都属于原来的学校，换学校时一并还原。
  const changeSchool = (next: School) => {
    const [protocol] = protocolsOf(next);
    applyGateway({
      protocol,
      server: gatewayOf(next, protocol),
      port: 443,
      loginDomain: "",
      username: "",
      serverIpOverride: "",
      binaryPath: "",
    });
  };

  const changeProtocol = (protocol: CampusVpnProtocol) => {
    const byName = protocol !== "easyconnect";
    let gateway = protocolOf(draft.server) ? gatewayOf(school, protocol) : "";
    // 这两种协议按域名校验证书，不接受固定 IP，改用已知网关。
    if (byName && looksLikeIpLiteral(draft.server)) {
      gateway = gatewayOf(protocol === "motionpro" ? "tongji" : "fudan", protocol);
    }
    applyGateway({
      protocol,
      server: gateway || draft.server,
      serverIpOverride: byName ? "" : draft.serverIpOverride,
      binaryPath: byName ? "" : draft.binaryPath,
    });
  };

  // 已知网关只支持一种协议，填写后直接切换过去。
  const commitServer = () => {
    const protocol = protocolOf(draft.server);
    if (protocol && protocol !== draft.protocol) changeProtocol(protocol);
    else void persist(undefined, { quietValidation: true });
  };

  const setPingHost = (host: string) => {
    const target: ProbeTarget = pingTarget ?? {
      name: t("setupCampus.customProbeName"),
      host,
      port: 0,
      protocol: "icmp",
      weight: 100,
      timeoutMs: 2000,
    };
    const others = draft.probeTargets.filter((item) => item !== pingTarget);
    patchDraft({ probeTargets: [{ ...target, host }, ...others] });
  };

  const tongji = school === "tongji";
  const protocolText: Record<CampusVpnProtocol, { label: MessageKey; hint: MessageKey }> = {
    motionpro: { label: "setupCampus.motionproProtocol", hint: "setupCampus.motionproHint" },
    atrust: tongji
      ? { label: "setupCampus.atrustBackupProtocol", hint: "setupCampus.atrustBackupHint" }
      : { label: "setupCampus.atrustProtocol", hint: "setupCampus.atrustHint" },
    easyconnect: { label: "setupCampus.easyconnectProtocol", hint: "setupCampus.easyconnectHint" },
  };
  // 保留当前协议，避免旧设置在列表里消失。
  const protocolOptions = [...new Set([...protocolsOf(school), draft.protocol])].map((value) => ({
    value,
    label: t(protocolText[value].label),
  }));
  const gatewayHint =
    tongji && motionpro ? "setupCampus.gatewayHintTongji" : easyconnect ? undefined : "setupCampus.gatewayHint";

  const serverError =
    showValidation && draft.managed && !draft.server.trim() ? t("setupCampus.serverRequired") : undefined;
  const usernameError =
    showValidation && draft.managed && !atrust && !draft.username.trim()
      ? t(account.usernameRequired)
      : undefined;
  const passwordError =
    showValidation && draft.managed && !atrust && !passwordSaved && !draft.password.trim()
      ? t(account.passwordRequired)
      : undefined;

  return (
    <>
      <ConfigTabs />
      <PageHeader
        eyebrow={t("configTabs.parallel")}
        title={t("setupCampus.title")}
        subtitle={draft.managed && atrust ? t("setupCampus.atrustSubtitle") : undefined}
        showSaveState
      />

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          {school !== "other" && school === schoolOf(config.campusVpn.server) ? (
            <DualCampusCard
              key={school + String(config.tongjiVpn.enabled) + String(config.campusVpn.enabled)}
              config={config}
              onSwitch={() => {
                dirtyRef.current = false;
                setTestResult(null);
                setDetected(null);
                const latest = useAppStore.getState().config;
                if (latest) setDraft(draftFromConfig(latest));
              }}
            />
          ) : null}
          <Card>
            <CardHeader title={t(dual ? "dual.fudan" : "setupCampus.localSocks")} icon={<ServerCog size={15} />} />
            <div className="grid grid-cols-1 items-end gap-4 sm:grid-cols-2">
              <Field label={t("setupCampus.socksPort")}>
                <TextInput
                  type="number"
                  min={1}
                  max={65535}
                  value={draft.socksPort}
                  onChange={(event) => patchDraft({ socksPort: Number(event.target.value) })}
                  onBlur={() => void persist(undefined, { quietValidation: true })}
                />
              </Field>
              <Switch
                checked={draft.managed}
                onChange={(managed) => {
                  patchDraft({ managed });
                  setTestResult(null);
                  setShowValidation(false);
                  void persist({ managed }, { quietValidation: true });
                }}
                label={draft.managed ? t("setupCampus.managed") : t("setupCampus.reuse")}
              />
            </div>
          </Card>

          <Card>
            <CardHeader title={t("setupCampus.connection")} icon={<ShieldCheck size={15} />} />
            <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
              <Field label={t("setupCampus.school")} hint={t("setupCampus.schoolHint")}>
                <Select
                  value={school}
                  disabled={dual}
                  options={[
                    { value: "fudan", label: t("setupCampus.schoolFudan") },
                    { value: "tongji", label: t("setupCampus.schoolTongji") },
                    { value: "other", label: t("setupCampus.schoolOther") },
                  ]}
                  onChange={(event) => changeSchool(event.target.value as School)}
                />
              </Field>
              {draft.managed ? (
                <>
                  <Field
                    label={t("setupCampus.protocol")}
                    hint={t(protocolText[draft.protocol].hint)}
                  >
                    <Select
                      value={draft.protocol}
                      options={protocolOptions}
                      onChange={(event) => changeProtocol(event.target.value as CampusVpnProtocol)}
                    />
                  </Field>
                  <Field
                    label={t("setupCampus.server")}
                    required
                    error={serverError}
                    hint={gatewayHint ? t(gatewayHint) : undefined}
                    className="sm:col-span-2"
                  >
                    <TextInput
                      value={draft.server}
                      readOnly={dual}
                      onChange={(event) => patchDraft({ server: event.target.value })}
                      onBlur={commitServer}
                      placeholder={gatewayOf(school, draft.protocol) || "vpn.example.edu.cn"}
                      spellCheck={false}
                      invalid={Boolean(serverError)}
                      className="font-mono text-[12px]"
                    />
                  </Field>
                </>
              ) : null}
            </div>
          </Card>

          {draft.managed && atrust ? (
            <Card>
              <CardHeader
                title={t("setupCampus.atrustSessionTitle")}
                icon={<GlobeLock size={15} />}
                actions={
                  <Badge tone={sessionCached ? "ok" : "muted"}>
                    {t(sessionCached ? "setupCampus.sessionCached" : "setupCampus.sessionEmpty")}
                  </Badge>
                }
              />
              <p className="text-[12px] leading-5 text-ink-soft">{t("setupCampus.atrustSessionDesc")}</p>
              <div className="mt-4 flex flex-wrap items-center gap-3">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={<Trash2 size={13} />}
                  loading={busy === "vpn-clear"}
                  disabled={Boolean(busy) || !sessionCached}
                  onClick={async () => {
                    const cleared = await clearVpnSession();
                    if (cleared) setTestResult(null);
                  }}
                >
                  {t("setupCampus.clearSession")}
                </Button>
              </div>
            </Card>
          ) : null}

          {draft.managed && !atrust ? (
            <Card>
              <CardHeader title={t(account.title)} icon={<KeyRound size={15} />} />
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <Field label={t(account.username)} required error={usernameError}>
                  <TextInput
                    value={draft.username}
                    onChange={(event) => patchDraft({ username: event.target.value })}
                    onBlur={() => void persist(undefined, { quietValidation: true })}
                    placeholder={t(account.placeholder)}
                    autoComplete="username"
                    invalid={Boolean(usernameError)}
                  />
                </Field>
                <Field
                  label={t(account.password)}
                  required
                  error={passwordError}
                  hint={passwordSaved ? t("setupCampus.passwordSaved") : t("setupCampus.passwordPlaceholder")}
                >
                  <PasswordInput
                    value={draft.password}
                    onChange={(event) => patchDraft({ password: event.target.value })}
                    onBlur={() => void persist(undefined, { quietValidation: true })}
                    placeholder={passwordSaved ? "••••••••" : undefined}
                    autoComplete="current-password"
                    invalid={Boolean(passwordError)}
                  />
                </Field>
                {easyconnect ? (
                  <Field
                    label={t("setupCampus.totp")}
                    hint={totpSaved ? t("setupCampus.totpSaved") : t("setupCampus.totpHint")}
                    className="sm:col-span-2"
                  >
                    <PasswordInput
                      value={draft.totp}
                      onChange={(event) => patchDraft({ totp: event.target.value })}
                      onBlur={() => void persist(undefined, { quietValidation: true })}
                      placeholder={totpSaved ? "••••••••" : "JBSWY3DPEHPK3PXP"}
                      className="font-mono text-[12px]"
                    />
                  </Field>
                ) : null}
              </div>
              {motionpro ? (
                <p className="mt-4 text-[12px] leading-5 text-ink-soft">{t("setupCampus.motionproNotes")}</p>
              ) : null}
            </Card>
          ) : null}

          <Card>
            <CardHeader
              title={t("setupCampus.campusDetect")}
              subtitle={t(dual ? "dual.detection" : "setupCampus.campusDetectHint")}
              icon={<ScanSearch size={15} />}
              actions={
                <Badge tone={draft.autoDetectCampus ? "ok" : "muted"} icon={<ScanSearch size={11} />}>
                  {draft.autoDetectCampus ? t("setupCampus.campusDetect") : t("common.disabled")}
                </Badge>
              }
            />
            <Field
              label={t("campusCard.pingTarget")}
              hint={t(school === "tongji" ? "campusCard.pingHintTongji" : "campusCard.pingHint")}
            >
              <TextInput
                value={pingTarget?.host ?? ""}
                onChange={(event) => setPingHost(event.target.value)}
                onBlur={() => void persist(undefined, { quietValidation: true })}
                placeholder={school === "tongji" ? undefined : "10.134.140.1"}
                className="font-mono text-[12px]"
              />
            </Field>
          </Card>

          {draft.managed ? (
            <Card>
              <CardHeader title={t("setupCampus.serverOptions")} icon={<ServerCog size={15} />} />
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
                <Field label={t("setupCampus.port")}>
                  <TextInput
                    type="number"
                    min={1}
                    max={65535}
                    value={draft.port}
                    onChange={(event) => patchDraft({ port: Number(event.target.value) })}
                    onBlur={() => void persist(undefined, { quietValidation: true })}
                  />
                </Field>
                {atrust ? (
                  <Field
                    label={t("setupCampus.loginDomain")}
                    hint={t("setupCampus.loginDomainHint")}
                    className="sm:col-span-2 lg:col-span-3"
                  >
                    <TextInput
                      value={draft.loginDomain}
                      onChange={(event) => patchDraft({ loginDomain: event.target.value })}
                      onBlur={() => void persist(undefined, { quietValidation: true })}
                      spellCheck={false}
                    />
                  </Field>
                ) : null}
                {easyconnect ? (
                  <>
                    <Field
                      label={t("setupCampus.serverIpOptional")}
                      hint={t("setupCampus.serverIpHint")}
                      className="sm:col-span-2"
                    >
                      <TextInput
                        value={draft.serverIpOverride}
                        onChange={(event) => patchDraft({ serverIpOverride: event.target.value })}
                        onBlur={() => void persist(undefined, { quietValidation: true })}
                        placeholder="202.120.224.58"
                        className="font-mono text-[12px]"
                      />
                    </Field>
                    <Field label={t("setupCampus.keepaliveHost")} hint={t("setupCampus.keepaliveHint")}>
                      <TextInput
                        value={draft.keepaliveHost}
                        onChange={(event) => patchDraft({ keepaliveHost: event.target.value })}
                        onBlur={() => void persist(undefined, { quietValidation: true })}
                        placeholder="223.5.5.5"
                        className="font-mono text-[12px]"
                      />
                    </Field>
                    <Field label={t("setupCampus.keepalivePort")}>
                      <TextInput
                        type="number"
                        value={draft.keepalivePort}
                        onChange={(event) => patchDraft({ keepalivePort: Number(event.target.value) })}
                        onBlur={() => void persist(undefined, { quietValidation: true })}
                      />
                    </Field>
                  </>
                ) : null}
              </div>

              {!easyconnect ? (
                <div className="mt-4 rounded-xl border border-line bg-card px-3.5 py-2.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone="brand" icon={<ShieldCheck size={11} />}>
                      {t("setupCampus.builtinSidecar")}
                    </Badge>
                  </div>
                  <p className="mt-1.5 text-[11.5px] leading-5 text-ink-muted">
                    {t("setupCampus.builtinSidecarHint")}
                  </p>
                </div>
              ) : (
                <div className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
                  <Field label={t("setupCampus.binary")} hint={t("setupCampus.detectHint")}>
                    <div className="flex gap-2">
                      <TextInput
                        value={draft.binaryPath}
                        onChange={(event) => patchDraft({ binaryPath: event.target.value })}
                        onBlur={() => void persist(undefined, { quietValidation: true })}
                        placeholder={t("setupCampus.binaryPlaceholder")}
                        className="font-mono text-[12px]"
                      />
                      <Button
                        variant="secondary"
                        size="md"
                        icon={<ScanSearch size={14} />}
                        onClick={async () => {
                          const result = await detectVpnBinary();
                          setDetected(result);
                        }}
                      >
                        {t("setupCampus.detect")}
                      </Button>
                    </div>
                  </Field>
                </div>
              )}
            </Card>
          ) : null}

          <CampusAdvancedCard
            draft={draft}
            protocol={draft.protocol}
            school={school}
            onPatch={patchDraft}
            onCommit={(patch) => void persist(patch, { quietValidation: true })}
          />

          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              loading={busy === "vpn-test"}
              disabled={Boolean(busy)}
              onClick={async () => {
                setTestResult(null);
                const ok = await persist();
                if (ok) setTestResult(await testVpn());
              }}
              icon={<ShieldCheck size={14} />}
            >
              {t(dual ? "dual.testPrimary" : !draft.managed ? "setupCampus.testSocks" : atrust ? "setupCampus.testAtrust" : "setupCampus.test")}
            </Button>
          </div>
        </div>

        <div className="space-y-5">
          <CampusCard />
          {draft.managed && easyconnect ? (
            <Card>
              <CardHeader title={t("setupCampus.binaryStatus")} icon={<RadioTower size={15} />} />
              {detected ? (
                <>
                  <Row
                    label={t("setupCampus.handshake")}
                    value={t(detected.running ? "setupCampus.testOk" : "setupCampus.testFailed")}
                  />
                  <Row label="SOCKS" value={detected.socksPort ? String(detected.socksPort) : "—"} />
                  <Row label="Service" value={detected.serviceLabel ?? "—"} />
                  <div className="mt-2 break-all font-mono text-[10.5px] text-ink-muted">
                    {detected.binaryPath ?? t("setupCampus.notFound")}
                  </div>
                  {detected.binaryPath?.includes("Resources/bin") ? (
                    <Badge tone="ok" className="mt-2">
                      {t("setupCampus.builtinVersionBadge")}
                    </Badge>
                  ) : null}
                </>
              ) : (
                <p className="text-[12px] leading-5 text-ink-muted">{t("setupCampus.binaryHelp")}</p>
              )}
            </Card>
          ) : null}
          {testResult ? (
            <Card>
              <CardHeader
                title={testResult.ok ? t("setupCampus.testOk") : t("setupCampus.testFailed")}
                icon={
                  testResult.ok ? (
                    <CheckCircle2 size={15} className="text-[var(--ok)]" />
                  ) : (
                    <XCircle size={15} className="text-[var(--err)]" />
                  )
                }
              />
              <div className="text-[11.5px] leading-5 text-ink-soft">{testResult.message}</div>
              <div className="mt-2 max-h-40 space-y-0.5 overflow-y-auto scroll-slim font-mono text-[10px] text-ink-muted">
                {testResult.logLines.map((line, index) => (
                  <div key={index}>{line}</div>
                ))}
              </div>
            </Card>
          ) : null}
        </div>
      </div>

      <div className="mt-6 flex items-center justify-between">
        <Button variant="ghost" icon={<ArrowLeft size={14} />} onClick={() => navigate(ROUTES.dashboard)}>
          {t("nav.dashboard")}
        </Button>
      </div>
    </>
  );
}
