import { Field, Select, Switch, TextInput } from "@/components/ui";
import { subscriptionFormatLabel, formatBytes, trafficUsage } from "@/lib/format";
import type { NodeSelectionConfig, SubscriptionConfig, SubscriptionFetchMode } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { TechnicalDetails } from "./TechnicalDetails";

export function NodeOptions() {
  const { t, language, config, patchConfig, subscription } = useAppStore();
  const sub = config!.subscription;
  const node = config!.nodeSelection;
  const local = sub.url?.startsWith("file://") || subscription?.localOnly;
  const update = (changes: Partial<SubscriptionConfig>) =>
    void patchConfig((c) => ({ ...c, subscription: { ...c.subscription, ...changes, ...(local ? { useRemoteProvider: false } : {}) } }));
  const test = (changes: Partial<NodeSelectionConfig>) =>
    void patchConfig((c) => ({ ...c, nodeSelection: { ...c.nodeSelection, ...changes } }));
  const fields = [
    ["intervalSeconds", "nodeSelection.interval", 30, 86400],
    ["toleranceMs", "nodeSelection.tolerance", 0, 65535],
    ["updateIntervalHours", "setupSubscription.autoUpdate", 0, 168],
  ] as const;

  return (
    <details className="fold">
      <summary>{t("common.advanced")}</summary>
      <div className="space-y-4" key={sub.activeId}>
        <div className="grid grid-cols-2 gap-5">
          <Switch label={t("sub.enable")} disabled={!sub.url} checked={sub.enabled} onChange={(enabled) => update({ enabled })} />
          <Switch label={t("setupSubscription.remoteProvider")} checked={sub.useRemoteProvider && !local}
            disabled={local} onChange={(useRemoteProvider) => update({ useRemoteProvider })}
            description={t(local ? "setupSubscription.localHint" : "setupSubscription.remoteProviderHint")} />
        </div>
        <div className="grid grid-cols-3 gap-4">
          <Field label={t("nodeSelection.testUrl")} className="col-span-3">
            <TextInput defaultValue={node.testUrl} onBlur={({ target }) => {
              if (!target.value.trim()) target.value = node.testUrl;
              if (target.value !== node.testUrl) test({ testUrl: target.value.trim() });
            }} />
          </Field>
          {fields.map(([key, label, min, max]) => {
            const value = key === "updateIntervalHours" ? sub[key] : node[key];
            return <Field key={key} label={t(label)} hint={key === "intervalSeconds" && t("nodeSelection.intervalHint")}>
              <TextInput type="number" min={min} max={max} defaultValue={value} onBlur={({ target }) => {
                if (!target.value || !target.validity.valid) target.value = String(value);
                if (+target.value !== value) {
                  if (key === "updateIntervalHours") update({ [key]: +target.value });
                  else test({ [key]: +target.value });
                }
              }} />
            </Field>;
          })}
        </div>
        <Field label={t("setupSubscription.fetchMode")} hint={t("setupSubscription.fetchModeHint")}>
          <Select value={sub.fetchMode ?? "auto"} onChange={(e) => update({ fetchMode: e.target.value as SubscriptionFetchMode })}
            options={[
              { value: "auto", label: t("setupSubscription.fetchModeAuto") },
              { value: "direct", label: t("setupSubscription.fetchModeDirect") },
              { value: "systemProxy", label: t("setupSubscription.fetchModeSystem") },
              { value: "custom", label: t("setupSubscription.fetchModeCustom") },
            ]} />
        </Field>
        {sub.fetchMode === "custom" && <Field label={t("setupSubscription.fetchProxy")} hint={t("setupSubscription.fetchProxyHint")}>
          <TextInput defaultValue={sub.fetchProxy ?? ""} onBlur={(e) => update({ fetchProxy: e.target.value.trim() || null })} />
        </Field>}
        <p className="muted">{t("setupSubscription.fetchIpAuthHint")}</p>
        {sub.url && <p>
          {t("setupSubscription.format")} · {subscriptionFormatLabel(subscription?.format, language)} ·
          {t("setupSubscription.groupCount")} {subscription?.groupCount ?? "—"} ·
          {sub.traffic ? t("format.used", { used: formatBytes(trafficUsage(sub.traffic).used) }) : t("format.unknown")}
        </p>}
        <TechnicalDetails raw={subscription?.warnings?.join("\n")} />
        <ul className="muted space-y-1">
          <li>{t("setupSubscription.tip1")}</li><li>{t("setupSubscription.tip2")}</li><li>{t("setupSubscription.tip3")}</li>
        </ul>
      </div>
    </details>
  );
}
