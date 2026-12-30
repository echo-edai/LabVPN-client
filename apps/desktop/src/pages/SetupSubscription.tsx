import { Gauge, Square } from "lucide-react";
import { useState } from "react";
import { Link } from "react-router-dom";
import { NodeList } from "@/components/features/NodeList";
import { NodeOptions } from "@/components/features/NodeOptions";
import { SubscriptionInput } from "@/components/features/SubscriptionInput";
import { SubscriptionOverview } from "@/components/features/SubscriptionOverview";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { PageHeader } from "@/components/layout/PageHeader";
import { Button, Card, Segmented } from "@/components/ui";
import { ROUTES } from "@/lib/constants";
import { relativeTime } from "@/lib/format";
import { displayName, results } from "@/lib/nodes";
import { useAppStore } from "@/stores/app";
import { useNodes } from "@/stores/nodes";

export function SetupSubscription() {
  const { t, busy, config, engine } = useAppStore();
  const { loading, data, error, legacy, sync } = useNodes();
  const [editing, setEditing] = useState(false);
  const sub = config!.subscription;
  if (!sub.url && !sub.profiles?.length && !sub.proxyCount) return (
    <section className="empty-sub">
      <PageHeader title={t("setup.paste")} />
      <SubscriptionInput onImported={() => setEditing(false)}><NodeOptions /></SubscriptionInput>
    </section>
  );
  return (
    <>
      <PageHeader title={t("nav.setupSubscription")} actions={
        <span className="muted">{t("node.count", { count: data.nodes.length || sub.proxyCount || 0 })}</span>
      } />
      <SubscriptionOverview onEditing={setEditing} />
      {!editing && <Card className="mt-4 space-y-3">
        {(error || legacy) && <div role="alert">
          {t(legacy ? "node.old" : "node.error")}{" "}
          {legacy ? <Link className="text-brand underline" to={ROUTES.settings}>{t("issue.settings")}</Link> :
            <Button size="sm" disabled={Boolean(busy)} onClick={() => void sync(config!, !!engine?.running)}>{t("node.retry")}</Button>}
          <TechnicalDetails raw={error} />
        </div>}
        {loading ? <p role="status">{t("common.loading")}</p> : data.nodes.length ? <>
          <NodeActions key={data.subscriptionId} />
          <NodeList key={data.subscriptionId} />
        </> : !error && !legacy && <p>{t("node.none")}</p>}
      </Card>}
      <NodeOptions />
    </>
  );
}

function NodeActions() {
  const { t, busy, chooseNode, language } = useAppStore();
  const { data, test, progress, cancel, choosing, legacy } = useNodes();
  const { count, down, fastest } = results(data.nodes);
  const [manual, setManual] = useState(false);
  const mode = manual ? "manual" : data.mode;
  const disabled = Boolean(busy || choosing || data.testing);
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <fieldset disabled={disabled}>
          <Segmented value={mode} onChange={async (next) => {
            if (next === "auto") {
              if (data.mode === "auto" || await chooseNode(null)) setManual(false);
            } else if (data.current) {
              await chooseNode(data.current);
            } else setManual(true);
          }} options={[{ value: "auto", label: t("node.auto") }, { value: "manual", label: t("node.manual") }]} />
        </fieldset>
        {data.testing ?
          <div className="flex items-center gap-3">
            <span role="status" className="tabular-nums">{t("node.testing", { done: progress?.done ?? 0, total: progress?.total ?? data.nodes.length })}</span>
            <Button icon={<Square size={15} />} onClick={() => void cancel()}>{t("node.stop")}</Button>
          </div> :
          <Button variant="primary" icon={<Gauge size={18} />} disabled={disabled || legacy} onClick={() => void test()}>
            {t("node.testAll")}
          </Button>}
      </div>
      <div className="muted space-y-1">
        <p>{t("node.hint")}</p>
        {manual && data.mode === "auto" && <p>{t("node.manualHint")}</p>}
        {data.mode === "manual" && <div className="flex items-center gap-3">
          <span>{t("node.fixed")}</span>
          <Button size="sm" disabled={disabled} onClick={async () => {
            if (await chooseNode(null)) setManual(false);
          }}>{t("node.returnAuto")}</Button>
        </div>}
        <div aria-live="polite" className="flex flex-wrap items-baseline gap-x-3">
          {!data.testing && count + down > 0 && count + down < data.nodes.length &&
            <p>{t("node.partial", { done: count + down, total: data.nodes.length })}</p>}
          {!data.testing && count + down === data.nodes.length && <p className="font-medium text-ink">
            {fastest ? t("node.summary", { count, down, name: displayName(fastest.name, t("nav.setupSubscription")),
              ms: fastest.delay ?? 0 }) : t("node.noResults", { down })}
          </p>}
          {data.lastTestedAt && <span className="hint">{t("node.last", { time: relativeTime(data.lastTestedAt, language) })}</span>}
        </div>
      </div>
    </>
  );
}
