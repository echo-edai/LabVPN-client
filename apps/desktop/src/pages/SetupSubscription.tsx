import { ArrowLeft, BookmarkPlus, Check, CloudDownload, Layers, Link2, Radio, RefreshCw, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";

import { ConfigTabs } from "@/components/features/ConfigTabs";
import { PageHeader } from "@/components/layout/PageHeader";
import { Badge, Button, Card, CardHeader, Field, Progress, Row, Select, Switch, TextInput } from "@/components/ui";
import { ROUTES } from "@/lib/constants";
import {
  formatBytes,
  relativeTime,
  subscriptionFormatLabel,
  trafficUsage,
  truncateMiddle,
} from "@/lib/format";
import type { SavedSubscription, SubscriptionFetchMode } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function SetupSubscription() {
  const t = useAppStore((state) => state.t);
  const language = useAppStore((state) => state.language);
  const config = useAppStore((state) => state.config);
  const subscription = useAppStore((state) => state.subscription);
  const patchConfig = useAppStore((state) => state.patchConfig);
  const importSubscription = useAppStore((state) => state.importSubscription);
  const addSubscription = useAppStore((state) => state.addSubscription);
  const selectSubscription = useAppStore((state) => state.selectSubscription);
  const deleteSubscription = useAppStore((state) => state.deleteSubscription);
  const refreshSubscription = useAppStore((state) => state.refreshSubscription);
  const testSubscription = useAppStore((state) => state.testSubscription);
  const busy = useAppStore((state) => state.busy);
  const navigate = useNavigate();

  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [autoUpdate, setAutoUpdate] = useState(12);
  const [remoteProvider, setRemoteProvider] = useState(true);
  const [subEnabled, setSubEnabled] = useState(true);
  const [fetchMode, setFetchMode] = useState<SubscriptionFetchMode>("auto");
  const [fetchProxy, setFetchProxy] = useState("");
  const [usage, setUsage] = useState<ReturnType<typeof trafficUsage>>(null);

  const activeUrl = config?.subscription.url ?? "";
  const activeId = config?.subscription.activeId ?? null;
  const profiles: SavedSubscription[] = config?.subscription.profiles ?? [];

  useEffect(() => {
    if (!config) return;
    setAutoUpdate(config.subscription.updateIntervalHours);
    setRemoteProvider(config.subscription.useRemoteProvider);
    setSubEnabled(config.subscription.enabled);
    setFetchMode(config.subscription.fetchMode ?? "auto");
    setFetchProxy(config.subscription.fetchProxy ?? "");
    setUsage(trafficUsage(config.subscription.traffic, language));
  }, [config, language]);

  useEffect(() => {
    if (!config) return;
    setUrl(config.subscription.url);
    setName(config.subscription.name);
  }, [config?.subscription.activeId, config?.subscription.url]);

  const persistSubscriptionPrefs = async (
    overrides?: Partial<{
      enabled: boolean;
      autoUpdate: number;
      remoteProvider: boolean;
      fetchMode: SubscriptionFetchMode;
      fetchProxy: string;
    }>,
    options?: { preserveRemoteDecision?: boolean },
  ) => {
    const nextAutoUpdate = overrides?.autoUpdate ?? autoUpdate;
    const nextRemote = overrides?.remoteProvider ?? remoteProvider;
    const nextEnabled = overrides?.enabled ?? subEnabled;
    const nextFetchMode = overrides?.fetchMode ?? fetchMode;
    const nextFetchProxy = (overrides?.fetchProxy ?? fetchProxy).trim();
    return patchConfig((latest) => ({
      ...latest,
      subscription: {
        ...latest.subscription,
        enabled: nextEnabled && latest.subscription.url.trim().length > 0,
        updateIntervalHours: Number.isFinite(nextAutoUpdate) ? nextAutoUpdate : latest.subscription.updateIntervalHours,
        useRemoteProvider: options?.preserveRemoteDecision
          ? latest.subscription.useRemoteProvider
          : nextRemote,
        fetchMode: nextFetchMode,
        fetchProxy: nextFetchProxy ? nextFetchProxy : null,
      },
    }));
  };

  return (
    <>
      <ConfigTabs />
      <PageHeader
        eyebrow={t("configTabs.parallel")}
        title={t("setupSubscription.title")}
        subtitle={t("setupSubscription.subtitle")}
        showSaveState
        actions={<Badge tone="brand" icon={<CloudDownload size={11} />}>Clash / mihomo</Badge>}
      />

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <Card>
            <CardHeader
              title={t("setupSubscription.savedTitle", { count: profiles.length })}
              icon={<Layers size={15} />}
            />
            {profiles.length === 0 ? (
              <div className="rounded-lg border border-dashed border-line px-3.5 py-4 text-[12px] text-ink-muted">
                {t("setupSubscription.savedEmpty")}
              </div>
            ) : (
              <div className="space-y-2">
                {profiles.map((profile) => {
                  const isActive =
                    activeId ? profile.id === activeId : Boolean(activeUrl && profile.url === activeUrl);
                  return (
                    <div
                      key={profile.id}
                      className={`flex flex-col gap-3 rounded-xl border px-3.5 py-3 transition sm:flex-row sm:items-center sm:justify-between ${
                        isActive
                          ? "border-brand/55 bg-[var(--brand-soft)]"
                          : "border-line bg-card hover:border-line-strong"
                      }`}
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span
                            className={`h-2 w-2 shrink-0 rounded-full ${
                              isActive ? "bg-[var(--ok)]" : "bg-ink-muted/35"
                            }`}
                          />
                          <span className="truncate text-[13px] font-medium text-ink">
                            {profile.name || profile.id}
                          </span>
                          {isActive ? (
                            <Badge tone="brand" icon={<Check size={10} />}>
                              {t("setupSubscription.active")}
                            </Badge>
                          ) : null}
                          {(profile.proxyCount ?? 0) > 0 ? (
                            <Badge tone="muted">
                              {t("common.nodesUnit", { count: profile.proxyCount ?? 0 })}
                            </Badge>
                          ) : null}
                        </div>
                        <div
                          className="mt-1 truncate font-mono text-[11px] text-ink-muted"
                          title={profile.url}
                        >
                          {truncateMiddle(profile.url, 60)}
                        </div>
                        <div className="mt-0.5 text-[10.5px] text-ink-muted">
                          {profile.lastUpdated
                            ? `${t("setupSubscription.lastUpdate")}: ${relativeTime(profile.lastUpdated, language)}`
                            : t("setupSubscription.uncached")}
                        </div>
                      </div>

                      <div className="flex shrink-0 items-center gap-1.5">
                        {isActive ? (
                          <Button
                            size="sm"
                            variant="secondary"
                            icon={<RefreshCw size={12} />}
                            loading={busy === "subscription"}
                            disabled={Boolean(busy)}
                            onClick={() => void refreshSubscription()}
                          >
                            {t("common.refresh")}
                          </Button>
                        ) : (
                          <Button
                            size="sm"
                            variant="secondary"
                            loading={busy === "subscription"}
                            disabled={Boolean(busy)}
                            onClick={async () => {
                              await selectSubscription(profile.id);
                            }}
                          >
                            {t("setupSubscription.activate")}
                          </Button>
                        )}
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={<Trash2 size={13} />}
                          loading={busy === "subscription-delete"}
                          disabled={Boolean(busy)}
                          aria-label={t("common.remove")}
                          onClick={() => void deleteSubscription(profile.id)}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </Card>

          <Card>
            <CardHeader title={t("setupSubscription.addTitle")} icon={<Link2 size={15} />} />
            <div className="space-y-4">
              <Field label={t("setupSubscription.urlLabel")} hint={t("setupSubscription.initHint")}>
                <TextInput
                  value={url}
                  onChange={(event) => setUrl(event.target.value)}
                  placeholder={t("setupSubscription.urlPlaceholder")}
                  className="font-mono text-[12px]"
                  spellCheck={false}
                />
              </Field>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                <Field label={t("setupSubscription.nameLabel")} className="sm:col-span-1">
                  <TextInput
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                    placeholder={t("setupSubscription.namePlaceholder")}
                  />
                </Field>
                <Field label={t("setupSubscription.autoUpdate")}>
                  <TextInput
                    type="number"
                    min={0}
                    max={168}
                    value={autoUpdate}
                    onChange={(event) => setAutoUpdate(Number(event.target.value))}
                    onBlur={() => void persistSubscriptionPrefs()}
                  />
                </Field>
                <div className="flex items-end pb-2">
                  <Switch
                    checked={subEnabled}
                    onChange={(enabled) => {
                      setSubEnabled(enabled);
                      void persistSubscriptionPrefs({ enabled });
                    }}
                    label={t("common.enabled")}
                  />
                </div>
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                <div className="flex items-end pb-2 sm:col-span-1">
                  <Switch
                    checked={remoteProvider}
                    onChange={(next) => {
                      setRemoteProvider(next);
                      void persistSubscriptionPrefs({ remoteProvider: next });
                    }}
                    label={t("setupSubscription.remoteProvider")}
                  />
                </div>
                <div className="sm:col-span-2" />
              </div>
              <div className="hint">{t("setupSubscription.remoteProviderHint")}</div>

              <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                <Field label={t("setupSubscription.fetchMode")} hint={t("setupSubscription.fetchModeHint")}>
                  <Select
                    value={fetchMode}
                    onChange={(event) => {
                      const next = event.target.value as SubscriptionFetchMode;
                      setFetchMode(next);
                      void persistSubscriptionPrefs({ fetchMode: next });
                    }}
                    options={[
                      { value: "auto", label: t("setupSubscription.fetchModeAuto") },
                      { value: "direct", label: t("setupSubscription.fetchModeDirect") },
                      { value: "systemProxy", label: t("setupSubscription.fetchModeSystem") },
                      { value: "custom", label: t("setupSubscription.fetchModeCustom") },
                    ]}
                  />
                </Field>
                {fetchMode === "custom" ? (
                  <Field
                    label={t("setupSubscription.fetchProxy")}
                    hint={t("setupSubscription.fetchProxyHint")}
                    className="sm:col-span-2"
                  >
                    <TextInput
                      value={fetchProxy}
                      onChange={(event) => setFetchProxy(event.target.value)}
                      onBlur={() => void persistSubscriptionPrefs()}
                      placeholder="http://127.0.0.1:7897"
                      className="font-mono text-[12px]"
                    />
                  </Field>
                ) : null}
              </div>
              <div className="hint">{t("setupSubscription.fetchIpAuthHint")}</div>

              <div className="flex flex-wrap gap-2 pt-1">
                <Button
                  variant="primary"
                  icon={<CloudDownload size={15} />}
                  loading={busy === "subscription"}
                  onClick={async () => {
                    const ok = await importSubscription(url.trim(), name.trim() || undefined);
                    if (ok) await persistSubscriptionPrefs(undefined, { preserveRemoteDecision: true });
                  }}
                  disabled={!url.trim() || Boolean(busy)}
                >
                  {t("setupSubscription.importAndActivate")}
                </Button>
                <Button
                  variant="secondary"
                  icon={<BookmarkPlus size={14} />}
                  loading={busy === "subscription-add"}
                  onClick={() => void addSubscription(url.trim(), name.trim() || undefined)}
                  disabled={!url.trim() || Boolean(busy)}
                >
                  {t("setupSubscription.saveOnly")}
                </Button>
                <Button
                  variant="ghost"
                  icon={<Radio size={14} />}
                  loading={busy === "subscription-test"}
                  onClick={() => void testSubscription(url.trim())}
                  disabled={!url.trim() || Boolean(busy)}
                >
                  {t("setupSubscription.test")}
                </Button>
              </div>
            </div>
          </Card>
        </div>

        <div className="space-y-5">
          <Card>
            <CardHeader
              title={t("setupSubscription.current")}
              icon={<CloudDownload size={15} />}
              actions={
                <Badge tone={subscription?.enabled ? "ok" : "muted"}>
                  {subscription?.enabled ? t("common.enabled") : t("common.disabled")}
                </Badge>
              }
            />
            <Row
              label={t("setupSubscription.format")}
              value={subscriptionFormatLabel(subscription?.format, language)}
            />
            <Row label={t("setupSubscription.nodeCount")} value={`${subscription?.proxyCount ?? 0}`} />
            <Row label={t("setupSubscription.groupCount")} value={`${subscription?.groupCount ?? 0}`} />
            <Row
              label={t("setupSubscription.lastUpdate")}
              value={relativeTime(subscription?.lastUpdated ?? null, language)}
            />
            {usage ? (
              <div className="mt-3">
                <div className="mb-1.5 flex items-center justify-between text-[11px]">
                  <span className="text-ink-muted">{t("setupSubscription.usage")}</span>
                  <span className="text-ink-soft">
                    {formatBytes(usage.used)} / {usage.total > 0 ? formatBytes(usage.total) : "∞"}
                  </span>
                </div>
                <Progress ratio={usage.ratio} tone={usage.ratio > 0.9 ? "err" : "brand"} />
                <div className="mt-1.5 text-[10.5px] text-ink-muted">{usage.expireText}</div>
              </div>
            ) : null}
            {subscription?.warnings?.length ? (
              <div className="mt-3 space-y-1">
                {subscription.warnings.map((warning, index) => (
                  <div key={index} className="text-[10.5px] text-[var(--warn)]">
                    · {warning}
                  </div>
                ))}
              </div>
            ) : null}
          </Card>

          <Card className="bg-[var(--brand-soft)]/40">
            <div className="text-[12px] font-semibold text-ink">{t("setupSubscription.tipsTitle")}</div>
            <ul className="mt-2 space-y-1.5 text-[11.5px] leading-4 text-ink-muted">
              <li>· {t("setupSubscription.tip1")}</li>
              <li>· {t("setupSubscription.tip2")}</li>
              <li>· {t("setupSubscription.tip3")}</li>
            </ul>
          </Card>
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
