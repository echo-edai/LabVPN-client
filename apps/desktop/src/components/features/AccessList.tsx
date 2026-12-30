import { CircleAlert, CircleCheck, CircleMinus, Loader2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Button } from "@/components/ui";
import { campusRows, hasSubscription } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import { displayName, speed } from "@/lib/nodes";
import { useAppStore } from "@/stores/app";
import { useNodes } from "@/stores/nodes";
import { useRecovery } from "@/stores/useRecovery";
import type { Failure } from "@/lib/problems";

type State = "waiting" | "good" | "bad" | "checking";
const icons = { waiting: CircleMinus, good: CircleCheck, bad: CircleAlert, checking: Loader2 };
function AccessRow({ label, text, state, children }: { label: string; text: string; state: State; children?: ReactNode }) {
  const Icon = icons[state];
  return (
    <li className="access-row">
      <strong>{label}</strong>
      <span className="flex min-w-0 items-center gap-2 text-ink-soft" aria-live="polite">
        <Icon size={17} className="shrink-0" data-state={state} />{text}
      </span>
      {children}
    </li>
  );
}

function International() {
  const { t, engine, config, chooseNode } = useAppStore();
  const { data, checked, loading, error, fastest, choosing, progress } = useNodes();
  const navigate = useNavigate();
  const sub = hasSubscription(config!);
  const current = data.nodes.find((n) => n.name === data.current);
  const grade = current && speed(current);
  const down = grade === "down" && checked === current?.name;
  const pending = loading || (data.testing && (!current || grade === "testing"));
  const status = (): [State, string] => {
    if (!sub) return ["waiting", t(config!.subscription.url ? "sub.off" : "home.noSub")];
    if (!engine?.running) return ["waiting", t(data.mode === "auto" ? "home.automatic" : "home.offline")];
    if (error) return ["bad", t("home.cannot")];
    if (pending) return ["checking", progress && progress.total > 1
      ? t("node.testing", { ...progress }) : t("node.checking")];
    if (!current || !grade) return ["waiting", t("home.noNode")];
    const name = displayName(current.name, t("nav.setupSubscription"));
    if (checked !== current.name) return ["waiting", name + " · " + t("node.unknown")];
    if (down) return ["bad", name + " · " + t("node.down")];
    if (current.delay === null || grade === "unknown" || grade === "testing") return ["waiting", t("node.unknown")];
    return ["good", [name, t("format.delay", { ms: current.delay }), t(`node.${grade}`)].join(" · ")];
  };
  const [state, text] = status();
  return (
    <AccessRow label={t("home.overseas")} text={text} state={state}>
      {down && engine?.running ? <Button size="sm" disabled={data.testing || choosing} onClick={async () => {
        const name = await fastest();
        if (!name || !await chooseNode(null)) navigate(ROUTES.setupSubscription);
      }}>{t("home.fastest")}</Button> :
        <Link to={ROUTES.setupSubscription}>{t(!sub ? "home.add" : "home.change")}</Link>}
    </AccessRow>
  );
}

export function AccessList({ activeFailure }: { activeFailure: Failure | null }) {
  const { t, config, engine, vpn, tongji, campus, busy, testSsh } = useAppStore();
  const [sshOk, setSshOk] = useState<boolean | null>(null);
  const recovery = useRecovery();
  const ssh = config!.sshProxy;
  const schools = campusRows(config!, vpn, tongji, campus, Boolean(engine?.running));
  const direct = !engine?.running || !hasSubscription(config!) || ["smart", "strict", "direct"].includes(config!.routing.preset);
  return (
    <section className="access">
      <h2>{t("home.access")}</h2>
      <ul>
        <International />
        {!schools.length && <AccessRow label={t("home.campus")} text={t("campus.unset")} state="waiting">
          <Link to={ROUTES.setupCampus}>{t("home.add")}</Link>
        </AccessRow>}
        {schools.map((row) => {
          const main = row.failure && activeFailure?.campus && row.failure.second === activeFailure.second;
          return <AccessRow key={row.name} label={t(schools.length === 1 ? "home.campus" : row.name)}
            text={t(row.failure ? main ? "home.problem" : "home.bad" : row.text)} state={row.failure ? "bad" : row.good ? "good" : "waiting"}>
            {row.failure && !main && <Button size="sm" onClick={() => recovery(row.failure)}>{t("common.fix")}</Button>}
          </AccessRow>;
        })}
        <AccessRow label={t("home.domestic")} text={t(direct ? "home.direct" : "home.custom")} state="good" />
        {ssh.enabled && <AccessRow label={t("home.ssh")} state={sshOk === null ? "waiting" : sshOk ? "good" : "bad"}
          text={t(!ssh.host ? "home.sshSetup" : sshOk === null ? "home.sshReady" : sshOk ? "home.sshGood" : "home.sshBad")}>
          {!ssh.host ? <Link to={ROUTES.setupSsh}>{t("home.sshEdit")}</Link> :
          <Button size="sm" variant="ghost" disabled={Boolean(busy)} loading={busy === "ssh-test"}
            onClick={async () => setSshOk((await testSsh(ssh.host, ssh.port))?.ok ?? null)}>{t("home.sshTest")}</Button>}
        </AccessRow>}
      </ul>
    </section>
  );
}
