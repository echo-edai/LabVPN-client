import {
  ArrowDownToLine,
  FileDown,
  BadgeInfo,
  CloudDownload,
  FolderOpen,
  Gauge,
  Info,
  Laptop,
  Link2,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Wrench,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";

import { WatermelonDay } from "@/components/features/Watermelon";
import { PageHeader } from "@/components/layout/PageHeader";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  Field,
  Modal,
  Row,
  Segmented,
  Select,
  Switch,
  TextInput,
} from "@/components/ui";
import { APP_VERSION, ROUTES } from "@/lib/constants";
import { formatDuration } from "@/lib/format";
import type { AppConfig, Language, ThemeMode, ThemePreset } from "@/lib/types";
import { useAppStore } from "@/stores/app";

const THEME_PRESET_SWATCHES: Array<{ id: ThemePreset; accent: string; bg: string }> = [
  { id: "watermelon", accent: "#f96b63", bg: "#3f7322" },
  { id: "claude", accent: "#d97757", bg: "#21201e" },
  { id: "cobalt", accent: "#4f8cff", bg: "#151b27" },
  { id: "emerald", accent: "#22b886", bg: "#121f1c" },
  { id: "violet", accent: "#9b7bff", bg: "#181526" },
  { id: "mono", accent: "#e4e4e7", bg: "#18181b" },
];

export function Settings() {
  const t = useAppStore((state) => state.t);
  const language = useAppStore((state) => state.language);
  const themePreset = useAppStore((state) => state.themePreset);
  const config = useAppStore((state) => state.config);
  const system = useAppStore((state) => state.system);
  const core = useAppStore((state) => state.core);
  const engine = useAppStore((state) => state.engine);
  const envelope = useAppStore((state) => state.envelope);
  const busy = useAppStore((state) => state.busy);
  const patchConfig = useAppStore((state) => state.patchConfig);
  const installHelper = useAppStore((state) => state.installHelper);
  const uninstallHelper = useAppStore((state) => state.uninstallHelper);
  const startHelperElevated = useAppStore((state) => state.startHelperElevated);
  const setSystemProxy = useAppStore((state) => state.setSystemProxy);
  const setAutostart = useAppStore((state) => state.setAutostart);
  const setThemeMode = useAppStore((state) => state.setThemeMode);
  const setThemePreset = useAppStore((state) => state.setThemePreset);
  const setLanguage = useAppStore((state) => state.setLanguage);
  const refreshSubscription = useAppStore((state) => state.refreshSubscription);
  const exportDiagnostics = useAppStore((state) => state.exportDiagnostics);
  const openPath = useAppStore((state) => state.openPath);
  const update = useAppStore((state) => state.update);
  const updateChecking = useAppStore((state) => state.updateChecking);
  const updateDownloading = useAppStore((state) => state.updateDownloading);
  const checkUpdate = useAppStore((state) => state.checkUpdate);
  const downloadUpdate = useAppStore((state) => state.downloadUpdate);
  const skipUpdate = useAppStore((state) => state.skipUpdate);
  const resetConfig = useAppStore((state) => state.resetConfig);
  const pushToast = useAppStore((state) => state.pushToast);

  const [mixedPortInput, setMixedPortInput] = useState("");
  const [controllerPortInput, setControllerPortInput] = useState("");
  const [mtuInput, setMtuInput] = useState("");
  const [resetOpen, setResetOpen] = useState(false);

  useEffect(() => {
    if (!config) return;
    setMixedPortInput(String(config.engine.mixedPort));
    setControllerPortInput(String(config.engine.controllerPort));
    setMtuInput(String(config.engine.tun.mtu));
  }, [config?.engine.mixedPort, config?.engine.controllerPort, config?.engine.tun.mtu]);

  if (!config) return null;

  const currentVersion = system?.appVersion ?? APP_VERSION;
  const rawHelperVersion = system?.helperVersion?.trim() ?? "";
  const formattedHelperVersion = rawHelperVersion
    ? rawHelperVersion.startsWith("v")
      ? rawHelperVersion
      : `v${rawHelperVersion}`
    : "—";
  const helperMismatch = Boolean(
    system?.helperInstalled &&
      rawHelperVersion &&
      rawHelperVersion.replace(/^v/i, "") !== currentVersion.replace(/^v/i, ""),
  );
  // Windows 不安装系统服务，特权服务按需启动、随主程序退出
  const helperOnDemand = system?.os === "windows";

  const commitNumberField = (
    raw: string,
    fallback: number,
    min: number,
    max: number,
    setter: (value: string) => void,
    apply: (current: AppConfig, num: number) => AppConfig,
  ) => {
    const parsed = Number(raw);
    if (!Number.isFinite(parsed) || parsed < min || parsed > max) {
      setter(String(fallback));
      return;
    }
    const normalized = Math.round(parsed);
    setter(String(normalized));
    if (normalized !== fallback) {
      void patchConfig((current) => apply(current, normalized));
    }
  };

  return (
    <>
      <PageHeader
        eyebrow="PREFERENCES"
        title={t("settings.title")}
        subtitle={t("settings.subtitle")}
        showSaveState
      />

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-2">
        <Card>
          <CardHeader title={t("settings.appearance")} icon={<Laptop size={15} />} />
          <div className="space-y-4">
            <div className="space-y-2">
              <div className="text-[12.5px] text-ink-soft">{t("settings.themePreset")}</div>
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                {THEME_PRESET_SWATCHES.map((preset) => {
                  const selected = themePreset === preset.id;
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      aria-pressed={selected}
                      onClick={() => setThemePreset(preset.id)}
                      className={`flex items-center gap-2 rounded-lg border px-2.5 py-2 text-left text-[12px] transition ${
                        selected
                          ? "border-brand bg-[var(--brand-soft)] font-medium text-ink"
                          : "border-line bg-card text-ink-soft hover:border-line-strong hover:text-ink"
                      }`}
                    >
                      <span
                        className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full border border-white/15"
                        style={{ backgroundColor: preset.bg }}
                      >
                        <span
                          className="h-2.5 w-2.5 rounded-full"
                          style={{ backgroundColor: preset.accent }}
                        />
                      </span>
                      <span className="leading-tight">{t(`themePreset.${preset.id}`)}</span>
                    </button>
                  );
                })}
              </div>
            </div>
            {themePreset === "watermelon" && <WatermelonDay />}
            <div className="flex items-center justify-between gap-3">
              <span className="text-[12.5px] text-ink-soft">{t("settings.theme")}</span>
              <Segmented
                value={config.ui.theme}
                onChange={(theme: ThemeMode) => setThemeMode(theme)}
                options={[
                  { value: "system", label: t("settings.themeSystem") },
                  { value: "light", label: t("settings.themeLight") },
                  { value: "dark", label: t("settings.themeDark") },
                ]}
              />
            </div>
            <div className="flex items-center justify-between gap-3">
              <span className="text-[12.5px] text-ink-soft">{t("settings.language")}</span>
              <Segmented
                value={language}
                onChange={(nextLang: Language) => setLanguage(nextLang)}
                options={[
                  { value: "zh-CN", label: "简体中文" },
                  { value: "en-US", label: "English" },
                ]}
              />
            </div>
          </div>
        </Card>

        <Card>
          <CardHeader title={t("settings.behavior")} icon={<Gauge size={15} />} />
          <div className="space-y-4">
            <Switch
              checked={config.ui.tray}
              onChange={(tray) =>
                void patchConfig((current) => ({ ...current, ui: { ...current.ui, tray } }))
              }
              label={t("settings.tray")}
            />
            <Switch
              checked={config.ui.autoLaunch}
              disabled={Boolean(busy)}
              onChange={(autoLaunch) => void setAutostart(autoLaunch)}
              label={t("settings.autoLaunch")}
            />
            <p className="text-xs leading-5 text-ink-muted">{t("settings.cleanLaunchHint")}</p>
          </div>
        </Card>

        <Card className="xl:col-span-2">
          <CardHeader title={t("settings.engine")} icon={<Wrench size={15} />} />
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <Field label={t("settings.mixedPort")}>
              <TextInput
                type="number"
                value={mixedPortInput}
                onChange={(event) => setMixedPortInput(event.target.value)}
                onBlur={() =>
                  commitNumberField(
                    mixedPortInput,
                    config.engine.mixedPort,
                    1024,
                    65535,
                    setMixedPortInput,
                    (current, mixedPort) => ({ ...current, engine: { ...current.engine, mixedPort } }),
                  )
                }
              />
            </Field>
            <Field label={t("settings.controllerPort")}>
              <TextInput
                type="number"
                value={controllerPortInput}
                onChange={(event) => setControllerPortInput(event.target.value)}
                onBlur={() =>
                  commitNumberField(
                    controllerPortInput,
                    config.engine.controllerPort,
                    1024,
                    65535,
                    setControllerPortInput,
                    (current, controllerPort) => ({
                      ...current,
                      engine: { ...current.engine, controllerPort },
                    }),
                  )
                }
              />
            </Field>
            <Field label={t("settings.logLevel")}>
              <Select
                value={config.engine.logLevel}
                onChange={(event) =>
                  void patchConfig((current) => ({
                    ...current,
                    engine: { ...current.engine, logLevel: event.target.value },
                  }))
                }
                options={["silent", "error", "warning", "info", "debug"].map((level) => ({
                  value: level,
                  label: level,
                }))}
              />
            </Field>
            <Field label={t("settings.tunStack")}>
              <Select
                value={config.engine.tun.stack}
                onChange={(event) =>
                  void patchConfig((current) => ({
                    ...current,
                    engine: {
                      ...current.engine,
                      tun: { ...current.engine.tun, stack: event.target.value as AppConfig["engine"]["tun"]["stack"] },
                    },
                  }))
                }
                options={[
                  { value: "mixed", label: "mixed" },
                  { value: "system", label: "system" },
                  { value: "gvisor", label: "gvisor" },
                ]}
              />
            </Field>
            <Field label={t("settings.mtu")}>
              <TextInput
                type="number"
                value={mtuInput}
                onChange={(event) => setMtuInput(event.target.value)}
                onBlur={() =>
                  commitNumberField(
                    mtuInput,
                    config.engine.tun.mtu,
                    576,
                    9000,
                    setMtuInput,
                    (current, mtu) => ({
                      ...current,
                      engine: { ...current.engine, tun: { ...current.engine.tun, mtu } },
                    }),
                  )
                }
              />
            </Field>
            <div className="space-y-3 sm:col-span-2 lg:col-span-4">
              <div className="grid grid-cols-1 gap-x-8 gap-y-3 sm:grid-cols-2">
                <Switch
                  checked={config.engine.tun.enabled}
                  onChange={(enabled) =>
                    void patchConfig((current) => ({
                      ...current,
                      engine: { ...current.engine, tun: { ...current.engine.tun, enabled } },
                    }))
                  }
                  label={t("settings.tunMode")}
                  description={t("mode.tunHint")}
                />
                <Switch
                  checked={config.engine.tun.dnsHijack}
                  onChange={(dnsHijack) =>
                    void patchConfig((current) => ({
                      ...current,
                      engine: { ...current.engine, tun: { ...current.engine.tun, dnsHijack } },
                    }))
                  }
                  label={t("settings.dnsHijack")}
                />
                <Switch
                  checked={config.engine.systemProxy}
                  onChange={(systemProxy) =>
                    void patchConfig((current) => ({ ...current, engine: { ...current.engine, systemProxy } }))
                  }
                  label={t("settings.systemProxy")}
                />
                <Switch
                  checked={config.engine.allowLan}
                  onChange={(allowLan) =>
                    void patchConfig((current) => ({ ...current, engine: { ...current.engine, allowLan } }))
                  }
                  label={t("settings.allowLan")}
                />
                <Switch
                  checked={config.engine.ipv6}
                  onChange={(ipv6) =>
                    void patchConfig((current) => ({ ...current, engine: { ...current.engine, ipv6 } }))
                  }
                  label={t("settings.ipv6")}
                />
                <p className="text-xs leading-5 text-ink-muted">{t("settings.conflictsHint")}</p>
                <div className="flex items-center justify-between gap-3 rounded-xl border border-line bg-card px-3 py-2">
                  <span className="text-[11.5px] text-ink-muted">
                    {system
                      ? t(system.systemProxyEnabled ? "status.systemProxyOn" : "status.systemProxyOff")
                      : t("settings.proxyStatusUnknown")}
                  </span>
                  <div className="flex gap-1">
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={!engine?.running || Boolean(busy)}
                      onClick={() => void setSystemProxy(true)}
                    >
                      {t("settings.proxyEnable")}
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={!system?.systemProxyEnabled || Boolean(busy)}
                      onClick={() => void setSystemProxy(false)}
                    >
                      {t("settings.proxyDisable")}
                    </Button>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </Card>

        <Card>
          <CardHeader
            title={t("settings.helper")}
            icon={<ShieldCheck size={15} />}
            actions={
              <Badge tone={system?.helperRunning ? "ok" : system?.helperInstalled ? "warn" : "muted"}>
                {system?.helperRunning
                  ? t("settings.helperRunning")
                  : system?.helperInstalled
                    ? t("common.configured")
                    : t(helperOnDemand ? "settings.helperStopped" : "status.helperMissing")}
              </Badge>
            }
          />
          <p className="text-[11.5px] leading-5 text-ink-muted">
            {t(helperOnDemand ? "settings.helperDescOnDemand" : "settings.helperDesc")}
          </p>
          <div className="mt-3 grid grid-cols-2 gap-2 text-[11px]">
            <div className="rounded-lg border border-line bg-card px-2.5 py-1.5">
              <div className="text-ink-muted">{t("settings.helperVersion")}</div>
              <div className="font-mono text-ink-soft">{formattedHelperVersion}</div>
            </div>
            <div className="rounded-lg border border-line bg-card px-2.5 py-1.5">
              <div className="text-ink-muted">{t("settings.controllerPort")}</div>
              <div className="font-mono text-ink-soft">{engine?.controllerPort ?? "—"}</div>
            </div>
          </div>
          {helperMismatch ? (
            <div className="mt-2.5 rounded-lg border border-[var(--warn)]/30 bg-[var(--warn)]/10 px-2.5 py-1.5 text-[11px] text-[var(--warn)]">
              {t("settings.helperMismatch", { helper: formattedHelperVersion, app: currentVersion })}
            </div>
          ) : null}
          <div className="mt-3 flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="primary"
              disabled={
                Boolean(busy) ||
                Boolean(engine?.running) ||
                (helperOnDemand && system?.helperRunning && !helperMismatch)
              }
              loading={busy === "helper"}
              onClick={() => void installHelper()}
            >
              {t(
                helperOnDemand && !helperMismatch
                  ? "settings.helperStart"
                  : system?.helperInstalled
                    ? "settings.helperUpdate"
                    : "settings.helperInstall",
              )}
            </Button>
            {helperOnDemand ? null : (
              <Button
                size="sm"
                variant="secondary"
                disabled={Boolean(busy) || Boolean(engine?.running)}
                onClick={() => void startHelperElevated()}
              >
                {t("settings.helperElevated")}
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              disabled={
                Boolean(busy) || Boolean(engine?.running) || (helperOnDemand && !system?.helperRunning)
              }
              onClick={() => void uninstallHelper()}
            >
              {t(helperOnDemand ? "settings.helperStop" : "settings.helperUninstall")}
            </Button>
          </div>
          {system?.portConflicts?.length ? (
            <div className="mt-3 space-y-1">
              {system.portConflicts.map((conflict, index) => (
                <div key={index} className="text-[10.5px] text-[var(--warn)]">
                  · {conflict}
                </div>
              ))}
            </div>
          ) : null}
        </Card>

        <Card>
          <CardHeader title={t("settings.resources")} icon={<CloudDownload size={15} />} />
          <div className="space-y-3">
            <Button
              size="sm"
              variant="secondary"
              icon={<RefreshCw size={13} />}
              loading={busy === "subscription"}
              onClick={() => void refreshSubscription()}
              block
            >
              {t("settings.refreshSubscription")}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              icon={<Link2 size={13} />}
              onClick={async () => {
                const json = await useAppStore.getState().exportConfig();
                if (json) {
                  try {
                    await navigator.clipboard.writeText(json);
                    pushToast("success", t("toast.copied"));
                  } catch {
                    pushToast("error", t("toast.failed"));
                  }
                }
              }}
              block
            >
              {t("common.copyConfigJson")}
            </Button>
            <Link to={ROUTES.merge} className="block text-[11.5px] text-brand hover:underline">
              {t("nav.merge")} →
            </Link>
          </div>
          <div className="mt-4 border-t border-line pt-4">
            <div className="text-[12px] font-medium text-ink">{t("settings.reset")}</div>
            <div className="hint mt-0.5">{t("settings.resetHint")}</div>
            <Button
              size="sm"
              variant="danger"
              className="mt-2"
              icon={<RotateCcw size={13} />}
              onClick={() => setResetOpen(true)}
            >
              {t("settings.reset")}
            </Button>
          </div>
        </Card>

        <Card>
          <CardHeader title={t("settings.paths")} icon={<FolderOpen size={15} />} />
          {[
            { label: t("settings.dataDir"), value: envelope?.paths.dataDir, target: "data" },
            { label: t("settings.configFile"), value: envelope?.paths.configFile, target: "data" },
            { label: t("settings.coreDir"), value: envelope?.paths.coreDir, target: "core" },
            { label: t("settings.logsDir"), value: envelope?.paths.logsDir, target: "logs" },
          ].map((item) => (
            <div
              key={item.label}
              className="flex items-center justify-between gap-3 border-b border-line py-2 last:border-0"
            >
              <div className="min-w-0">
                <div className="text-[11.5px] text-ink-soft">{item.label}</div>
                <div className="truncate font-mono text-[10px] text-ink-muted" title={item.value}>
                  {item.value ?? "—"}
                </div>
              </div>
              <Button size="sm" variant="ghost" onClick={() => void openPath(item.target)}>
                {t("settings.openDir")}
              </Button>
            </div>
          ))}
          <Button
            size="sm"
            variant="secondary"
            icon={<FileDown size={12} />}
            onClick={() => void exportDiagnostics()}
            className="mt-3"
            block
          >
            {t("settings.diagnostics")}
          </Button>
        </Card>

        <Card>
          <CardHeader title={t("settings.about")} icon={<BadgeInfo size={15} />} />
          <Row label={t("settings.version")} value={`v${currentVersion}`} mono />
          <Row label={t("settings.coreVersion")} value={core?.version ?? t("common.unknown")} mono />
          <Row
            label={t("settings.latestVersion")}
            value={
              update
                ? `v${update.latest}${
                    update.hasUpdate
                      ? ""
                      : language === "zh-CN"
                        ? `（${t("update.upToDate")}）`
                        : ` (${t("update.upToDate")})`
                  }`
                : t("update.notChecked")
            }
            mono
          />
          <Row
            label={t("settings.uptime")}
            value={formatDuration(system?.appUptimeSecs ?? 0, language)}
          />
          <Row label={t("settings.license")} value={t("common.openSourceLicense")} />
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="secondary"
              icon={<RefreshCw size={12} />}
              loading={updateChecking}
              onClick={() => void checkUpdate(true)}
            >
              {t("update.check")}
            </Button>
            {update?.hasUpdate ? (
              <Button
                size="sm"
                variant="primary"
                loading={updateDownloading}
                icon={<ArrowDownToLine size={12} />}
                onClick={() => void downloadUpdate()}
              >
                {updateDownloading
                  ? t("update.downloading")
                  : update.downloadUrl && update.assetName
                    ? t("update.downloadInstall")
                    : t("update.download")}
              </Button>
            ) : null}
            {config.update.skippedVersion ? (
              <Button size="sm" variant="ghost" onClick={() => void skipUpdate("")}>
                {t("update.resume", { version: config.update.skippedVersion })}
              </Button>
            ) : null}
          </div>
          <div className="mt-3">
            <Switch
              checked={config.update.autoCheck}
              onChange={(autoCheck) =>
                void patchConfig((current) => ({ ...current, update: { ...current.update, autoCheck } }))
              }
              label={t("update.autoCheck")}
              description={t("update.autoCheckHint")}
            />
          </div>
          <div className="mt-3 flex items-start gap-2 rounded-lg border border-line bg-card px-2.5 py-2 text-[10.5px] text-ink-muted">
            <Info size={12} className="mt-0.5 shrink-0" />
            <span>{t("settings.aboutLicenseNote")}</span>
          </div>
          <div className="mt-2 flex items-start gap-2 rounded-lg border border-[var(--ok)]/20 bg-[var(--ok)]/5 px-2.5 py-2 text-[10.5px] text-ink-muted">
            <ShieldCheck size={12} className="mt-0.5 shrink-0 text-[var(--ok)]" />
            <span>{t("settings.aboutSecurityNote")}</span>
          </div>
          <div className="mt-2 flex items-center justify-between">
            <span className="font-mono text-[10px] text-ink-muted">github.com/echo-edai/LabVPN-client</span>
            <Link to={ROUTES.dashboard} className="text-[11px] text-brand hover:underline">
              {t("common.backOverview")}
            </Link>
          </div>
        </Card>
      </div>

      <Modal
        open={resetOpen}
        title={t("settings.reset")}
        onClose={() => setResetOpen(false)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setResetOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              loading={busy === "reset"}
              onClick={async () => {
                const ok = await resetConfig();
                setResetOpen(false);
                if (ok) window.location.reload();
              }}
            >
              {t("common.confirm")}
            </Button>
          </>
        }
      >
        {t("settings.resetHint")} {t("settings.resetConfirmExtra")}
      </Modal>
    </>
  );
}
