import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  CloudDownload,
  FileCode2,
  GraduationCap,
  Layers,
  Network,
  Play,
  RefreshCw,
  Route,
  SlidersHorizontal,
  TerminalSquare,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";

import { ConfigTabs } from "@/components/features/ConfigTabs";
import { DiagnosticsPanel } from "@/components/features/DiagnosticsPanel";
import { LiveHits } from "@/components/features/LiveHits";
import { RuleImportPanel } from "@/components/features/RuleImportPanel";
import { PageHeader } from "@/components/layout/PageHeader";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  CodeBlock,
  Field,
  Segmented,
  Select,
  Switch,
  Textarea,
  TextInput,
} from "@/components/ui";
import { PROTOCOL_LABELS } from "@/lib/campus";
import { ROUTES } from "@/lib/constants";
import { cn } from "@/lib/cn";
import { mergeUniqueEntries, parseEntryList } from "@/lib/format";
import type { AppConfig, ImportedRuleProfile, RoutingPreset } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function Merge() {
  const t = useAppStore((state) => state.t);
  const config = useAppStore((state) => state.config);
  const presetList = useAppStore((state) => state.presets);
  const preview = useAppStore((state) => state.preview);
  const patchConfig = useAppStore((state) => state.patchConfig);
  const saveConfig = useAppStore((state) => state.saveConfig);
  const applyConfig = useAppStore((state) => state.applyConfig);
  const connect = useAppStore((state) => state.connect);
  const loadPreview = useAppStore((state) => state.loadPreview);
  const validateRules = useAppStore((state) => state.validateRules);
  const busy = useAppStore((state) => state.busy);
  const engine = useAppStore((state) => state.engine);
  const nodeCandidates = useAppStore((state) => state.nodeCandidates);
  const loadNodeCandidates = useAppStore((state) => state.loadNodeCandidates);
  const chooseNode = useAppStore((state) => state.chooseNode);
  const navigate = useNavigate();

  const [preset, setPreset] = useState<RoutingPreset>("smart");
  const [adblock, setAdblock] = useState(false);
  const [geoRules, setGeoRules] = useState(true);
  const [enhancedRules, setEnhancedRules] = useState(false);
  const [highPriority, setHighPriority] = useState(false);
  const [customRules, setCustomRules] = useState("");
  const [importDraft, setImportDraft] = useState<ImportedRuleProfile | null>();
  const savedProfile = config?.routing.importedRules ?? null;
  const importedRules = importDraft === undefined ? savedProfile : importDraft;
  const [extraDomains, setExtraDomains] = useState("");
  const [previewTab, setPreviewTab] = useState<"rules" | "yaml">("rules");
  const [showPreview, setShowPreview] = useState(false);
  const [nodeMode, setNodeMode] = useState<"auto" | "manual">("auto");
  const [nodeSelected, setNodeSelected] = useState("");
  const [nodeTestUrl, setNodeTestUrl] = useState("http://www.gstatic.com/generate_204");
  const [nodeInterval, setNodeInterval] = useState(300);
  const [nodeTolerance, setNodeTolerance] = useState(50);

  useEffect(() => {
    if (!config) return;
    setPreset(config.routing.preset);
    setAdblock(config.routing.adblock);
    setGeoRules(config.routing.geoRules);
    setEnhancedRules(config.routing.enhancedRules);
    setHighPriority(config.routing.customRulesHighPriority);
    setCustomRules(config.routing.customRules.join("\n"));
    setExtraDomains(
      mergeUniqueEntries(
        config.routing.extraCampusDomains,
        config.campusVpn.customProxyDomains,
      ).join(", "),
    );
    setNodeMode(config.nodeSelection.mode);
    setNodeSelected(config.nodeSelection.selected ?? "");
    setNodeTestUrl(config.nodeSelection.testUrl);
    setNodeInterval(config.nodeSelection.intervalSeconds);
    setNodeTolerance(config.nodeSelection.toleranceMs);
    void loadPreview();
  }, [config, loadPreview]);

  useEffect(() => {
    void loadNodeCandidates();
  }, [loadNodeCandidates]);

  const buildDraftFrom = (
    latest: AppConfig,
    overrides?: Partial<{
      preset: RoutingPreset;
      adblock: boolean;
      geoRules: boolean;
      enhancedRules: boolean;
      highPriority: boolean;
      customRules: string;
      importedRules: ImportedRuleProfile | null;
      extraDomains: string;
      nodeMode: "auto" | "manual";
      nodeSelected: string;
      nodeTestUrl: string;
      nodeInterval: number;
      nodeTolerance: number;
    }>,
  ): AppConfig => {
    const nextExtra = overrides?.extraDomains ?? extraDomains;
    const syncedCampusDomains = parseEntryList(nextExtra);
    const nextNodeMode = overrides?.nodeMode ?? nodeMode;
    const nextNodeSelected = overrides?.nodeSelected ?? nodeSelected;
    const nextNodeTestUrl = overrides?.nodeTestUrl ?? nodeTestUrl;
    const nextNodeInterval = overrides?.nodeInterval ?? nodeInterval;
    const nextNodeTolerance = overrides?.nodeTolerance ?? nodeTolerance;
    const nextCustomRules = overrides?.customRules ?? customRules;
    const nextImported =
      overrides && "importedRules" in overrides ? (overrides.importedRules ?? null) : importedRules;
    return {
      ...latest,
      campusVpn: {
        ...latest.campusVpn,
        customProxyDomains: syncedCampusDomains,
      },
      nodeSelection: {
        mode: nextNodeMode,
        selected: nextNodeSelected.trim() ? nextNodeSelected.trim() : null,
        testUrl: nextNodeTestUrl.trim() || latest.nodeSelection.testUrl,
        intervalSeconds: Number.isFinite(nextNodeInterval) ? nextNodeInterval : latest.nodeSelection.intervalSeconds,
        toleranceMs: Number.isFinite(nextNodeTolerance) ? nextNodeTolerance : latest.nodeSelection.toleranceMs,
      },
      routing: {
        ...latest.routing,
        preset: overrides?.preset ?? preset,
        adblock: overrides?.adblock ?? adblock,
        geoRules: overrides?.geoRules ?? geoRules,
        enhancedRules: overrides?.enhancedRules ?? enhancedRules,
        importedRules: nextImported,
        customRulesHighPriority: overrides?.highPriority ?? highPriority,
        customRules: nextCustomRules
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
        extraCampusDomains: syncedCampusDomains,
      },
    };
  };

  const buildDraft = () => (config ? buildDraftFrom(config) : null);

  const autoSave = async (
    overrides?: Parameters<typeof buildDraftFrom>[1],
  ): Promise<boolean> => {
    const ok = await patchConfig((latest) => buildDraftFrom(latest, overrides));
    if (ok) {
      setImportDraft(undefined);
      await loadPreview();
      if (overrides?.nodeMode || overrides?.nodeSelected !== undefined) {
        await loadNodeCandidates();
      }
    }
    return ok;
  };

  const saveDraft = async (draft: AppConfig) => {
    const ok = await saveConfig(draft);
    if (ok) setImportDraft(undefined);
    return ok;
  };

  const applySaved = () => (useAppStore.getState().engine?.running ? applyConfig() : connect());

  const saveAndApplyRules = async () => {
    const draft = buildDraft();
    if (!draft || !(await saveDraft(draft))) return false;
    return applySaved();
  };

  const finish = async (andConnect: boolean) => {
    const draft = buildDraft();
    if (!draft) return;
    const ok = await saveDraft({ ...draft, ui: { ...draft.ui, setupCompleted: true, setupStep: 4 } });
    if (!ok) return;
    if (andConnect && !(await applySaved())) return;
    navigate(ROUTES.dashboard);
  };

  if (!config) return null;

  const subscriptionConfigured = config.subscription.enabled && Boolean(config.subscription.url);
  const vpnConfigured =
    config.campusVpn.enabled &&
    (!config.campusVpn.managed
      ? config.campusVpn.socksPort > 0
      : config.campusVpn.protocol === "atrust"
        ? Boolean(config.campusVpn.server.trim())
        : Boolean(config.campusVpn.username.trim()));
  const sshConfigured =
    config.sshProxy.enabled && config.sshProxy.routes.some((route) => route.value.trim());

  return (
    <>
      <ConfigTabs />
      <PageHeader
        eyebrow={t("configTabs.parallel")}
        title={t("merge.title")}
        subtitle={t("merge.subtitle")}
        showSaveState
        actions={
          <Button
            size="sm"
            variant="primary"
            icon={<Play size={13} />}
            onClick={() => void finish(true)}
            loading={busy === "save" || busy === "connect" || busy === "apply"}
          >
            {engine?.running ? t("merge.apply") : t("merge.applyAndConnect")}
          </Button>
        }
      />

      <div className="mb-5 grid grid-cols-1 gap-3 sm:grid-cols-3">
        {[
          {
            title: t("dashboard.subscriptionCard"),
            icon: CloudDownload,
            ok: subscriptionConfigured,
            detail: subscriptionConfigured
              ? t("common.nodesUnit", { count: config.subscription.proxyCount ?? 0 })
              : t("common.notConfigured"),
            to: ROUTES.setupSubscription,
          },
          {
            title: t("dashboard.vpnCard"),
            icon: GraduationCap,
            ok: vpnConfigured,
            detail: vpnConfigured
              ? config.campusVpn.managed
                ? `${PROTOCOL_LABELS[config.campusVpn.protocol]} · SOCKS :${config.campusVpn.socksPort}`
                : `SOCKS :${config.campusVpn.socksPort}`
              : t("common.notConfigured"),
            to: ROUTES.setupCampus,
          },
          {
            title: t("dashboard.sshCard"),
            icon: TerminalSquare,
            ok: sshConfigured,
            detail: sshConfigured ? `${config.sshProxy.host}:${config.sshProxy.port}` : t("common.disabled"),
            to: ROUTES.setupSsh,
          },
        ].map((item) => (
          <Link key={item.title} to={item.to}>
            <Card interactive className="flex flex-col gap-2.5 p-4">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-2.5">
                  <div
                    className={cn(
                      "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border",
                      item.ok
                        ? "border-[var(--ok)]/25 bg-[var(--ok)]/10 text-[var(--ok)]"
                        : "border-line bg-card text-ink-muted",
                    )}
                  >
                    <item.icon size={15} />
                  </div>
                  <span className="truncate text-[13px] font-medium text-ink">{item.title}</span>
                </div>
                <Badge tone={item.ok ? "ok" : "muted"} className="shrink-0 whitespace-nowrap">
                  {item.ok ? t("common.configured") : t("common.notConfigured")}
                </Badge>
              </div>
              <div className="truncate text-[11px] text-ink-muted">{item.detail}</div>
            </Card>
          </Link>
        ))}
      </div>

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <Card>
            <CardHeader
              title={t("nodeSelection.title")}
              subtitle={t("nodeSelection.hint")}
              icon={<Network size={15} />}
            />
            <div className="grid grid-cols-2 gap-2">
              <Button
                size="sm"
                variant={nodeMode === "auto" ? "primary" : "secondary"}
                onClick={() => {
                  setNodeMode("auto");
                  void autoSave({ nodeMode: "auto" });
                }}
              >
                {t("nodeSelection.auto")}
              </Button>
              <Button
                size="sm"
                variant={nodeMode === "manual" ? "primary" : "secondary"}
                onClick={() => {
                  setNodeMode("manual");
                  void autoSave({ nodeMode: "manual" });
                }}
              >
                {t("nodeSelection.manual")}
              </Button>
            </div>
            {nodeMode === "auto" ? (
              <div className="mt-3 grid grid-cols-2 gap-3">
                <Field label={t("nodeSelection.testUrl")} className="col-span-2">
                  <TextInput
                    value={nodeTestUrl}
                    onChange={(event) => setNodeTestUrl(event.target.value)}
                    onBlur={() => void autoSave()}
                    className="font-mono text-[12px]"
                    placeholder="http://www.gstatic.com/generate_204"
                  />
                </Field>
                <Field label={t("nodeSelection.interval")} hint={t("nodeSelection.intervalHint")}>
                  <TextInput
                    type="number"
                    value={nodeInterval}
                    onChange={(event) => setNodeInterval(Number(event.target.value))}
                    onBlur={() => void autoSave()}
                  />
                </Field>
                <Field label={t("nodeSelection.tolerance")}>
                  <TextInput
                    type="number"
                    value={nodeTolerance}
                    onChange={(event) => setNodeTolerance(Number(event.target.value))}
                    onBlur={() => void autoSave()}
                  />
                </Field>
              </div>
            ) : (
              <div className="mt-3 space-y-3">
                <Field
                  label={t("nodeSelection.node")}
                  hint={nodeCandidates.length === 0 ? t("nodeSelection.noNodes") : undefined}
                >
                  <Select
                    value={nodeSelected}
                    onChange={(event) => {
                      const next = event.target.value;
                      setNodeSelected(next);
                      void autoSave({ nodeSelected: next }).then(() => {
                        if (engine?.running && next.trim()) {
                          void chooseNode(next.trim());
                        }
                      });
                    }}
                    options={[
                      { value: "", label: "—" },
                      ...nodeCandidates.map((name) => ({ value: name, label: name })),
                    ]}
                  />
                </Field>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!nodeSelected.trim()}
                  onClick={() => void chooseNode(nodeSelected.trim())}
                >
                  <Play size={12} />
                  {t("nodeSelection.apply")}
                </Button>
              </div>
            )}
          </Card>

          <Card>
            <CardHeader
              title={t("merge.preset")}
              subtitle={t("merge.presetSubtitle")}
              icon={<SlidersHorizontal size={15} />}
            />
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {presetList.map((item) => {
                const isKnownPreset =
                  item.id === "smart" ||
                  item.id === "minimal" ||
                  item.id === "strict" ||
                  item.id === "global" ||
                  item.id === "direct";
                const label = isKnownPreset ? t(`merge.preset.${item.id}.label` as never) : item.label;
                const desc = isKnownPreset ? t(`merge.preset.${item.id}.desc` as never) : item.description;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => {
                      setPreset(item.id);
                      void autoSave({ preset: item.id });
                    }}
                    className={cn(
                      "rounded-xl border p-3 text-left transition",
                      preset === item.id
                        ? "border-[var(--brand)]/50 bg-[var(--brand-soft)]"
                        : "border-line bg-card hover:border-line-strong",
                    )}
                  >
                    <div className="flex items-center gap-2">
                      <span className="text-[12.5px] font-semibold text-ink">{label}</span>
                      {item.recommended ? (
                        <Badge tone="brand" className="!px-1.5 !py-0 !text-[9px]">
                          {t("merge.recommended")}
                        </Badge>
                      ) : null}
                    </div>
                    <div className="mt-1 line-clamp-2 text-[10.5px] leading-4 text-ink-muted">{desc}</div>
                  </button>
                );
              })}
            </div>
            <div className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
              <Switch
                checked={adblock}
                onChange={(next) => {
                  setAdblock(next);
                  void autoSave({ adblock: next });
                }}
                label={t("merge.adblock")}
              />
              <Switch
                checked={geoRules}
                onChange={(next) => {
                  setGeoRules(next);
                  void autoSave({ geoRules: next });
                }}
                label={t("merge.geoRules")}
              />
              <Switch
                checked={enhancedRules}
                onChange={(next) => {
                  setEnhancedRules(next);
                  void autoSave({ enhancedRules: next });
                }}
                label={t("merge.enhancedRules")}
              />
              <Switch
                checked={highPriority}
                onChange={(next) => {
                  setHighPriority(next);
                  void autoSave({ highPriority: next });
                }}
                label={t("merge.rulesHighPriority")}
                description={t("merge.rulesHighPriorityHint")}
              />
            </div>
            <div className="mt-4">
              <Field label={t("merge.extraDomains")} hint={t("setupCampus.extraDomainsHint")}>
                <TextInput
                  value={extraDomains}
                  onChange={(event) => setExtraDomains(event.target.value)}
                  onBlur={() => void autoSave()}
                  className="font-mono text-[12px]"
                  placeholder="science.org, nature.com"
                />
              </Field>
            </div>
          </Card>
          <RuleImportPanel
            profile={importedRules}
            savedProfile={savedProfile}
            onChange={setImportDraft}
            onApply={saveAndApplyRules}
            running={Boolean(engine?.running)}
            disabled={Boolean(busy)}
          />

          <Card>
            <CardHeader
              title={t("merge.customRules")}
              subtitle={t("merge.customRulesHint")}
              icon={<FileCode2 size={15} />}
              actions={
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    void validateRules(
                      customRules
                        .split("\n")
                        .map((line) => line.trim())
                        .filter(Boolean),
                    )
                  }
                >
                  {t("merge.validate")}
                </Button>
              }
            />
            <Textarea
              value={customRules}
              onChange={(event) => setCustomRules(event.target.value)}
              onBlur={() => void autoSave()}
              rows={6}
              placeholder={"DOMAIN-SUFFIX,openai.com,🚀 代理\nIP-CIDR,10.8.0.0/24,🐧 SSH 转发,no-resolve"}
            />
            <div className="mt-2 flex flex-wrap gap-1.5">
              {["DOMAIN", "DOMAIN-SUFFIX", "IP-CIDR", "GEOIP", "PROCESS-NAME", "RULE-SET"].map((type) => (
                <span key={type} className="chip font-mono text-[10px]">
                  {type}
                </span>
              ))}
            </div>
          </Card>
        </div>

        <div className="space-y-5">
          <Card>
            <CardHeader title={t("merge.summary")} icon={<Layers size={15} />} />
            <div className="grid grid-cols-2 gap-3">
              {[
                { label: t("merge.ruleCount"), value: preview?.stats.ruleCount ?? "—" },
                { label: t("merge.groupCount"), value: preview?.stats.groupCount ?? "—" },
                { label: t("merge.providerCount"), value: preview?.stats.providerCount ?? "—" },
                {
                  label: "TUN",
                  value: preview ? (preview.stats.tunEnabled ? t("common.enabled") : t("common.disabled")) : "—",
                },
              ].map((item) => (
                <div key={item.label} className="rounded-xl border border-line bg-card px-3 py-2.5">
                  <div className="text-[18px] font-semibold text-ink">{item.value}</div>
                  <div className="text-[10.5px] text-ink-muted">{item.label}</div>
                </div>
              ))}
            </div>
            <div className="mt-4">
              <div className="mb-1.5 flex items-center justify-between">
                <span className="text-[11px] font-medium text-ink-soft">{t("merge.warnings")}</span>
                <Button size="sm" variant="ghost" icon={<RefreshCw size={11} />} onClick={() => void loadPreview()}>
                  {t("common.refresh")}
                </Button>
              </div>
              {preview?.warnings.length ? (
                <div className="space-y-1">
                  {preview.warnings.map((warning, index) => (
                    <div key={index} className="flex items-start gap-1.5 text-[10.5px] leading-4 text-[var(--warn)]">
                      <AlertTriangle size={11} className="mt-0.5 shrink-0" />
                      <span>{warning}</span>
                    </div>
                  ))}
                </div>
              ) : (
                <div className="flex items-center gap-1.5 text-[11px] text-[var(--ok)]">
                  <CheckCircle2 size={12} />
                  {t("merge.noWarnings")}
                </div>
              )}
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("merge.preview")}
              icon={<Route size={15} />}
              actions={
                <>
                  <Segmented
                    size="sm"
                    value={previewTab}
                    onChange={setPreviewTab}
                    options={[
                      { value: "rules", label: t("merge.previewTabRules") },
                      { value: "yaml", label: t("merge.previewTabYaml") },
                    ]}
                  />
                  <Button size="sm" variant="ghost" onClick={() => setShowPreview((value) => !value)}>
                    {showPreview ? t("common.hide") : t("common.show")}
                  </Button>
                </>
              }
            />
            {showPreview ? (
              previewTab === "rules" ? (
                <div className="scroll-slim max-h-[320px] space-y-1 pr-1 font-mono text-[10.5px] leading-4 text-ink-soft">
                  {(preview?.rules ?? []).map((rule, index) => (
                    <div key={index} className="flex gap-2">
                      <span className="w-5 shrink-0 text-right text-ink-muted">{index + 1}</span>
                      <span className="break-all">{rule}</span>
                    </div>
                  ))}
                </div>
              ) : (
                <CodeBlock code={preview?.yaml ?? ""} maxHeight={320} />
              )
            ) : (
              <div className="text-[11.5px] leading-5 text-ink-muted">{t("merge.configPreviewHint")}</div>
            )}
          </Card>
        </div>
      </div>

      <div className="mt-5">
        <DiagnosticsPanel />
      </div>

      <div className="mt-5">
        <LiveHits />
      </div>

      <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
        <Button variant="ghost" onClick={() => navigate(ROUTES.setupSsh)}>
          {t("common.prev")}
        </Button>
        <Button
          variant="primary"
          icon={<ArrowRight size={14} />}
          loading={busy === "save" || busy === "connect" || busy === "apply"}
          onClick={() => void finish(true)}
        >
          {engine?.running ? t("merge.apply") : t("merge.applyAndConnect")}
        </Button>
      </div>
    </>
  );
}
