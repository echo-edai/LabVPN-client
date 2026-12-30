import { Bell, Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { Button, Card, Modal, Progress, Select } from "@/components/ui";
import { relativeTime, trafficUsage } from "@/lib/format";
import { displayName } from "@/lib/nodes";
import type { SavedSubscription } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { useNodes } from "@/stores/nodes";
import { SubscriptionInput } from "./SubscriptionInput";

export function SubscriptionOverview({ onEditing }: { onEditing: (editing: boolean) => void }) {
  const { t, config, language, busy, selectSubscription, refreshSubscription, deleteSubscription, patchConfig } = useAppStore();
  const { data, choosing } = useNodes();
  const sub = config!.subscription;
  const profiles = sub.profiles ?? [];
  const active = sub.activeId ?? profiles.find((p) => p.url === sub.url)?.id;
  const [editing, setProfile] = useState<SavedSubscription | "new" | null>(null);
  const setEditing = (profile: typeof editing) => { setProfile(profile); onEditing(!!profile); };
  const [remove, setRemove] = useState<SavedSubscription | null>(null);
  const [manage, setManage] = useState(false);
  const usage = trafficUsage(sub.traffic, language);
  const label = (name: string) => displayName(name, t("sub.title"));
  const disabled = Boolean(busy || choosing);
  return (
    <Card className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <div className="mr-auto min-w-0 max-w-[40%] flex-1">
          {profiles.length > 1 ?
            <Select aria-label={t("setupSubscription.current")} className="font-semibold" value={active ?? ""}
              disabled={disabled} onChange={(e) => void selectSubscription(e.target.value)}
              options={profiles.map((p) => ({ value: p.id, label: label(p.name) }))} />
            : <h2 className="break-words">{label(sub.name || profiles[0]?.name || "")}</h2>}
        </div>
        <Button size="sm" icon={<RefreshCw size={14} />} disabled={disabled} loading={busy === "subscription" && !editing}
          onClick={() => void refreshSubscription()}>{t("sub.shortUpdate")}</Button>
        <Button size="sm" icon={<Plus size={15} />} disabled={!!busy} aria-expanded={Boolean(editing)}
          onClick={() => { setEditing(editing ? null : "new"); setManage(false); }}>{t("sub.add")}</Button>
        <Button size="sm" variant="ghost" disabled={!!busy} aria-expanded={manage}
          onClick={() => { setManage(!manage); setEditing(null); }}>{t("sub.manage")}</Button>
      </div>
      {!sub.enabled && <div className="flex items-center gap-3 text-warn">
        {t("sub.off")}<Button size="sm" onClick={() => void patchConfig((c) => ({
          ...c, subscription: { ...c.subscription, enabled: true },
        }))}>{t("sub.enable")}</Button>
      </div>}
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2 text-[13px]">
        <span>{usage.remaining}</span>
        {usage.ratio !== null && <div className="min-w-20 max-w-48 flex-1">
          <Progress ratio={usage.ratio} tone={usage.ratio < 0.1 ? "warn" : "ok"} />
        </div>}
        <span className={usage.expired ? "text-err" : ""}>{usage.expireText}</span>
        <span className="ml-auto text-ink-muted">{t("sub.updated", { time: relativeTime(sub.lastUpdated, language) })}</span>
      </div>
      {data.notices.length > 0 && <details className="muted">
        <summary><Bell className="mr-1 inline" size={14} />{t("sub.notices", { count: data.notices.length })}</summary>
        <ul className="mt-2 space-y-1">{data.notices.map((text, i) => <li key={i}>{displayName(text, "—")}</li>)}</ul>
      </details>}
      {manage && <div className="divide-y divide-line">
        {(profiles.length ? profiles : [{ ...sub, id: "" }]).map((p) =>
          <div key={p.id} className="flex items-center gap-2 py-2">
            <div className="min-w-0 flex-1">
              <strong>{label(p.name)}</strong>
              <p className="hint">{p.lastUpdated ? t("common.nodesUnit", { count: p.proxyCount ?? 0 }) +
                " · " + relativeTime(p.lastUpdated, language) : t("setupSubscription.uncached")}</p>
            </div>
            {p.id === active || !p.id ? <span className="muted">{t("setupSubscription.active")}</span> :
              <Button size="sm" disabled={disabled} onClick={() => void selectSubscription(p.id)}>{t("setupSubscription.activate")}</Button>}
            <Button size="sm" disabled={!!busy} onClick={() => setEditing(p)}>{t("sub.edit")}</Button>
            {p.id && <Button size="sm" variant="ghost" disabled={disabled} onClick={() => setRemove(p)}>{t("common.remove")}</Button>}
          </div>)}
      </div>}
      {editing && <SubscriptionInput key={editing === "new" ? editing : editing.id}
        profile={editing === "new" ? undefined : editing} onImported={() => setEditing(null)} />}
      <Modal open={Boolean(remove)} title={t("sub.remove", { name: label(remove?.name ?? "") })}
        onClose={() => setRemove(null)} footer={<>
          <Button onClick={() => setRemove(null)}>{t("common.cancel")}</Button>
          <Button variant="danger" onClick={() => {
            if (remove) void deleteSubscription(remove.id);
            setRemove(null);
            setEditing(null);
          }}>
            {t("common.remove")}
          </Button>
        </>}>{t("sub.confirm")}</Modal>
    </Card>
  );
}
