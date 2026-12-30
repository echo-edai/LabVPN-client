import { ArrowRight, Gauge, Power, RefreshCw, Wrench, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Puppy } from "./Watermelon";
import { TechnicalDetails } from "./TechnicalDetails";
import { Button } from "@/components/ui";
import { hasAccess, hasSubscription } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import { formatDuration } from "@/lib/format";
import { speed } from "@/lib/nodes";
import { translateFailure, type Failure } from "@/lib/problems";
import { useAppStore } from "@/stores/app";
import { useNodes } from "@/stores/nodes";
import { useFastest, useRecovery } from "@/stores/useRecovery";

export function ConnectHero({ failure }: { failure: Failure | null }) {
  const { t, language, engine, config, busy, requestConnection, disconnect, system, authorize } = useAppStore();
  const { data, checked, error, choosing } = useNodes();
  const navigate = useNavigate();
  const recovery = useRecovery();
  const fastest = useFastest();
  const running = engine?.running;
  const hasSub = hasSubscription(config!);
  const campus = config!.campusVpn.enabled;
  const current = data.nodes.find((n) => n.name === data.current);
  const verified = current && checked === current.name && !error && !["testing", "unknown"].includes(speed(current));
  const unreachable = verified && speed(current) === "down";
  const checking = hasSub && (!verified || current.status !== "ok");
  const problem = failure && translateFailure(failure);
  const dual = config!.tongjiVpn.enabled;
  const askWindows = system?.os === "windows" && config!.engine.tun.enabled && !system.helperRunning;
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!running || !engine?.startedAt) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running, engine?.startedAt]);
  const seconds = (now - Date.parse(engine?.startedAt ?? "")) / 1000;

  function status() {
    if (busy === "disconnect" || (!failure && engine?.state === "stopping")) return {
      pose: "resting", title: t("status.disconnecting"), hint: t("home.stopping"),
      label: t("status.disconnecting"), disabled: true, icon: RefreshCw,
    } as const;
    if (busy === "helper" || busy === "repair") return {
      pose: "checking", title: t(busy === "helper" ? "service.authorizing" : "watermelon.retrying"),
      hint: t(busy === "helper" ? "service.wait" : "home.preparing"), label: t("common.loading"), disabled: true, icon: RefreshCw,
    } as const;
    if (["connect", "restart", "apply"].includes(busy ?? "") || (!failure && engine?.state === "starting")) return {
      pose: busy === "restart" ? "retrying" : "listening", title: t("status.connecting"),
      hint: askWindows ? [t("home.allow"), campus && t("home.connecting")].filter(Boolean).join(language === "zh-CN" ? "" : " ")
        : t(campus ? "home.connecting" : "home.preparing"),
      label: t("common.cancel"), icon: X, act: disconnect, quiet: true,
    } as const;
    if (problem) {
      const action = problem.action;
      const signIn = action === "account";
      const service = action === "service";
      const update = problem.kind === "serviceVersion" && system?.os !== "windows";
      const fix = ["ports", "managed", "restart"].includes(action) && (running || action !== "restart");
      const school = t(problem.second ? "setupCampus.schoolTongji" : "setupCampus.schoolFudan");
      const title = running && failure?.campus && problem.kind !== "incomplete"
        ? dual ? t("home.partialSchool", { school }) : t("home.partial")
        : t(problem.title);
      const hint = signIn && !problem.second && config!.campusVpn.protocol === "atrust"
        ? t("issue.signInWindow") : t(problem.body);
      return {
        pose: "failed", title, hint, icon: fix ? Wrench : RefreshCw, raw: problem.raw,
        label: t(signIn ? "issue.account" : action === "settings" ? "issue.settings" : update ? "issue.updateService"
          : action === "nodes" ? "issue.openNodes" : action === "campus" || action === "advanced" ? "issue.openCampus"
          : fix ? "common.fix" : "common.again"),
        act: () => recovery(failure), service, secondary: running && action !== "disconnect" && !service,
      } as const;
    }
    if (running) {
      if (unreachable) return {
        pose: "failed", title: t("home.failedNode"), hint: t("home.nodeAction"), icon: Gauge,
        label: t("home.fastest"), act: fastest, disabled: choosing || data.testing || !!busy, secondary: true,
      } as const;
      const hint = checking ? t(!data.current || error ? "home.checkNode" : "home.checking")
        : engine.mode !== "tun" ? t(system?.systemProxyEnabled || config!.engine.systemProxy ? "home.browser" : "home.manual")
        : t(hasSub || !campus ? "home.up" : "home.upSchool");
      return {
        pose: "online", title: t("status.connected"), hint, label: t("common.stop"), icon: Power,
        act: disconnect, duration: true, quiet: true,
      } as const;
    }
    if (!hasAccess(config!) || !config!.ui.setupCompleted && !hasSub && !config!.sshProxy.enabled && !config!.campusVpn.username) {
      return { pose: "idle", title: t("home.first"), hint: t("home.firstHint"),
        label: t("setup.start"), icon: ArrowRight, act: () => navigate(ROUTES.wizard) } as const;
    }
    return { pose: "idle", title: t("home.idle"), icon: Power, label: t("common.start"), act: requestConnection,
      hint: t(hasSub ? campus ? "home.idleBoth" : "home.idleSub" : campus ? "home.idleSchool" : "home.idleSsh"),
      disabled: !!busy } as const;
  }

  const state = status();
  return (
    <section className="hero">
      <div className="hero-content">
        <div aria-live="polite" aria-atomic="true">
          <h1>{state.title}</h1>
          <p className="mt-2 text-ink-soft">{state.hint}</p>
        </div>
        {state.duration && Number.isFinite(seconds) && <p className="mt-1 text-[13px] tabular-nums text-ink-muted">
          {t("home.duration", { time: formatDuration(Math.max(0, seconds), language) })}
        </p>}
        <div className="mt-5 flex flex-wrap items-center gap-3">
          <Button variant={state.quiet ? "secondary" : "primary"} size="lg" className="hero-action" icon={<state.icon size={19} />}
            disabled={state.disabled} onClick={(event) => {
              // 双击的第二下会落在换了文字的按钮上，例如刚点“连接”又被取消。
              if (event.detail < 2) void state.act?.();
            }}>
            {state.label}
            <span className="hero-illustration puppy-paper"><Puppy pose={state.pose} /></span>
          </Button>
          {state.secondary && <Button onClick={() => void disconnect()}>{t("common.stop")}</Button>}
          {state.service && <Button disabled={!!busy} onClick={() => void authorize("browser")}>{t("issue.browser")}</Button>}
        </div>
        <TechnicalDetails raw={state.raw} />
      </div>
    </section>
  );
}
