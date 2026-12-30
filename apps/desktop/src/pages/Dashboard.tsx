import { ArrowDown, ArrowUp, CircleCheck, CircleMinus, CircleX, Info, Stethoscope } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AccessList } from "@/components/features/AccessList";
import { ConnectHero } from "@/components/features/ConnectHero";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { Button } from "@/components/ui";
import { hasSubscription } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import { formatClock, formatSpeed, trafficUsage } from "@/lib/format";
import { api, isTauri } from "@/lib/ipc";
import { connectionHints, mainFailure, failureOf, type Failure } from "@/lib/problems";
import type { EnvironmentReport } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { useRecovery } from "@/stores/useRecovery";

export function Dashboard() {
  const { t, language, config, engine, vpn, tongji, system, failure, busy, refreshSubscription, traffic } = useAppStore();
  const fault = mainFailure(failure, engine, vpn, tongji);
  const sub = config!.subscription;
  const usage = trafficUsage(sub.traffic, language);
  const point = engine?.running && traffic.at(-1);
  const hints = fault ? [] : connectionHints(engine, language);
  return (
    <div className="dashboard">
      <ConnectHero failure={fault} />
      <AccessList activeFailure={fault} />
      <section className="home-info">
        {hints.map((hint) => <div key={hint} className="info-row"><Info size={16} className="shrink-0" />{hint}</div>)}
        {hasSubscription(config!) && <div className="info-row">
          <strong>{t("sub.title")}</strong>
          <span className={usage.expired ? "text-err" : ""}>{usage.remaining} · {usage.expireText}</span>
          <Button className="ml-auto" size="sm" disabled={Boolean(busy)} loading={busy === "subscription"}
            onClick={() => void refreshSubscription()}>{t("sub.update")}</Button>
        </div>}
        <div className="info-row tabular-nums">
          <strong>{t("home.speed")}</strong>
          <span className="inline-flex items-center gap-1"><ArrowDown size={16} />{t("home.download")} {formatSpeed(point ? point.down : 0)}</span>
          <span className="inline-flex items-center gap-1"><ArrowUp size={16} />{t("home.upload")} {formatSpeed(point ? point.up : 0)}</span>
        </div>
        {!fault && !hints.length && !!system?.proxyWarnings?.length && <div className="info-row">
          {t("home.proxyWarning")}<Link to={ROUTES.logs}>{t("home.show")}</Link>
        </div>}
      </section>
      <Checkup failure={fault} />
    </div>
  );
}

function Checkup({ failure }: { failure: Failure | null }) {
  const { t, busy, engine, restart } = useAppStore();
  const recover = useRecovery();
  const [report, setReport] = useState<EnvironmentReport | null>(null);
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const details = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!report && !error) return;
    details.current?.focus({ preventScroll: true });
    details.current?.scrollIntoView?.({ block: "nearest" });
  }, [report, error]);
  const check = async () => {
    setChecking(true);
    setError("");
    setReport(null);
    try {
      const result = await api.inspectEnvironment(true);
      if (!result?.checks?.length) setError("—");
      else setReport(result);
    } catch (e) {
      setError(failureOf(e).raw);
    } finally {
      setChecking(false);
    }
  };
  return (
    <section className="checkup">
      <div className="flex items-center gap-3">
        <Stethoscope size={18} /><h2>{t("home.help")}</h2>
        {engine?.running && !failure && !report && <Button className="ml-auto" variant="ghost" size="sm"
          disabled={checking || !!busy} onClick={() => void restart()}>{t("common.restart")}</Button>}
        <Button className={!engine?.running || failure || report ? "ml-auto" : ""} size="sm" disabled={!!busy}
          loading={checking} onClick={() => void check()}>{t("home.check")}</Button>
      </div>
      <div role="status" ref={details} tabIndex={-1}>
        {error && <div className="mt-3">{t("home.noCheck")}<TechnicalDetails raw={error === "—" ? "" : error} /></div>}
        {report && <div className="mt-4 space-y-2">
          <p className="muted">{!isTauri ? t("home.demo") : t("home.checkTime", { time: formatClock(report.checkedAt) })}</p>
          {(["systemRoute", "mixedProxy", "campusDns"] as const).map((key) => {
            const ok = report.checks.find((c) => c.name === key)?.ok;
            const Icon = ok == null ? CircleMinus : ok ? CircleCheck : CircleX;
            return <div key={key} className="flex items-center gap-2">
              <Icon size={16} data-state={ok == null ? "waiting" : ok ? "good" : "bad"} />
              {t(`home.${key}`)} · {t(ok == null ? "home.skip" : ok ? "home.pass" : "home.fail")}
            </div>;
          })}
          <TechnicalDetails raw={report.checks.map((item) => item.detail).join("\n")} />
          <div className="flex items-center justify-between gap-4">
            <span className="muted">{t(failure ? "home.fixFirst" : engine?.running ? "home.reconnectHint" : "home.offLineCheck")}</span>
            {!failure && <Button disabled={!!busy} onClick={() => { setReport(null); recover(null); }}>
              {t(engine?.running ? "common.fix" : "common.start")}
            </Button>}
          </div>
        </div>}
      </div>
    </section>
  );
}
