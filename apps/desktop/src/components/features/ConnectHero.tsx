import { Activity, AlertTriangle, Clock3, Globe2, Power, RefreshCw, ShieldCheck, Wifi } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";

import { WatermelonPower } from "@/components/features/Watermelon";
import { Badge, Button, Card, StatusDot } from "@/components/ui";
import { ROUTES } from "@/lib/constants";
import { cn } from "@/lib/cn";
import { formatDuration } from "@/lib/format";
import { useAppStore } from "@/stores/app";

export function ConnectHero() {
  const t = useAppStore((state) => state.t);
  const language = useAppStore((state) => state.language);
  const engine = useAppStore((state) => state.engine);
  const vpn = useAppStore((state) => state.vpn);
  const tongji = useAppStore((state) => (state.config?.tongjiVpn.enabled ? state.tongji : null));
  const failed = [vpn, tongji].find((item) => item?.enabled && item.state === "error");
  const campus = useAppStore((state) => state.campus);
  const busy = useAppStore((state) => state.busy);
  const watermelon = useAppStore((state) => state.themePreset === "watermelon");
  const connect = useAppStore((state) => state.connect);
  const disconnect = useAppStore((state) => state.disconnect);
  const restart = useAppStore((state) => state.restart);
  const system = useAppStore((state) => state.system);
  const navigate = useNavigate();

  const [nowMs, setNowMs] = useState(() => Date.now());
  const running = engine?.running ?? false;

  useEffect(() => {
    if (!running || !engine?.startedAt) return;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running, engine?.startedAt]);

  const connecting = busy === "connect" || busy === "restart" || engine?.state === "starting";
  const stopping = busy === "disconnect" || engine?.state === "stopping";
  const operationBusy = Boolean(busy) || connecting || stopping;
  const toggle = () => void (running ? disconnect() : connect());
  const hasError = Boolean(failed || engine?.lastError || engine?.state === "error");
  // 重连也会进入 starting，先判断重连，确保标题和插画同步。
  function heroStatus() {
    if (busy === "restart") return { pose: "retrying", title: "watermelon.retrying" } as const;
    if (connecting) return { pose: "listening", title: "status.connecting" } as const;
    if (stopping) return { pose: "idle", title: "status.disconnecting" } as const;
    if (hasError)
      return { pose: "failed", title: running ? "dashboard.heroRunning" : "watermelon.failed" } as const;
    if (running) return { pose: "online", title: "dashboard.heroRunning" } as const;
    return { pose: "idle", title: "dashboard.heroIdle" } as const;
  }
  const { pose, title } = heroStatus();
  const warningPattern = /失败|异常|未就绪|未启用|回退|冲突|占用|需要|warn|error|fail|conflict|fallback/i;
  const engineWarnings = (engine?.warnings ?? []).filter((item) => warningPattern.test(item));
  const engineNotices = (engine?.warnings ?? []).filter((item) => !warningPattern.test(item));
  const warnings = [...new Set([...engineWarnings, ...(system?.proxyWarnings ?? [])])];
  const notices = [...new Set(engineNotices)];
  const uptime = engine?.startedAt
    ? Math.max(0, Math.floor((nowMs - new Date(engine.startedAt).getTime()) / 1000))
    : 0;

  return (
    <Card className={cn("relative overflow-hidden p-0", watermelon && "flex h-full flex-col justify-center")}>
      <div className="relative flex flex-col-reverse items-center gap-6 p-6 md:flex-row md:items-center md:p-7">
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <Badge
              tone={running ? "ok" : "muted"}
              icon={<StatusDot tone={running ? "ok" : "muted"} pulse={running} />}
            >
              {running ? t("status.connected") : t("status.disconnected")}
            </Badge>
            {engine?.mode ? (
              <Badge tone="brand" icon={<Activity size={11} />}>
                {engine.mode === "tun" ? t("mode.tun") : t("mode.systemProxy")}
              </Badge>
            ) : null}
            {campus ? (
              <Badge tone={campus.onCampus ? "info" : "muted"} icon={<Wifi size={11} />}>
                {campus.onCampus ? t("status.onCampus") : t("status.offCampus")}
              </Badge>
            ) : null}
          </div>
          <h2 aria-live="polite" className="mt-3 text-[21px] font-semibold tracking-tight text-ink">
            {t(title)}
          </h2>
          <p className="mt-1 max-w-lg text-[12.5px] leading-5 text-ink-muted">{t("dashboard.heroDesc")}</p>

          <div className="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2 text-[12px] text-ink-muted">
            <span className="inline-flex items-center gap-1.5">
              <Globe2 size={13} />
              {running && engine?.helperMode
                ? t("status.helperRunning")
                : system
                  ? t(system.systemProxyEnabled ? "status.systemProxyOn" : "status.systemProxyOff")
                  : t("settings.proxyStatusUnknown")}
            </span>
            <span className="inline-flex items-center gap-1.5 tabular-nums">
              <Clock3 size={13} />
              {running ? `${t("dashboard.uptime")} ${formatDuration(uptime, language)}` : "—"}
            </span>
            <span className="inline-flex items-center gap-1.5 font-mono tabular-nums">
              <ShieldCheck size={13} />
              {engine?.mixedPort ? `127.0.0.1:${engine.mixedPort}` : "—"}
            </span>
          </div>

          <div className="mt-5 flex flex-wrap items-center gap-2.5">
            {running ? (
              <Button
                variant="danger"
                onClick={() => void disconnect()}
                disabled={operationBusy}
                loading={busy === "disconnect"}
              >
                {t("common.stop")}
              </Button>
            ) : (
              <Button
                variant="primary"
                onClick={() => void connect()}
                disabled={operationBusy}
                loading={connecting}
                icon={<Power size={15} />}
              >
                {t("common.start")}
              </Button>
            )}
            <Button
              variant="secondary"
              onClick={() => void restart()}
              disabled={!engine?.running || operationBusy}
              loading={busy === "restart"}
              icon={<RefreshCw size={14} />}
            >
              {t("common.restart")}
            </Button>
          </div>
          {running ? (
            <p className="mt-2.5 text-[11.5px] leading-5 text-ink-muted">
              {t("dashboard.healthHint")} · {t("dashboard.reconnectHint")}
            </p>
          ) : null}
          {notices.length ? (
            <div className="mt-3 rounded-xl border border-line bg-[var(--bg-elev)]/55 px-3.5 py-2.5 text-[12px] leading-5 text-ink-soft">
              <span className="mr-2 font-medium text-ink">{t("common.notice")}：</span>
              <span className="text-ink-muted">{notices.join("；")}</span>
            </div>
          ) : null}
          {warnings.length ? (
            <div
              role="status"
              className="mt-3 rounded-xl border border-[var(--warn)]/35 bg-[var(--warn)]/10 p-3 text-[12.5px] leading-5 text-ink-soft"
            >
              <p className="font-medium text-ink">{t("dashboard.proxyWarnings")}</p>
              <ul className="mt-1 list-disc space-y-1 pl-4">
                {warnings.map((warning) => (
                  <li key={warning}>{warning}</li>
                ))}
              </ul>
            </div>
          ) : null}
          {failed?.lastError ? (
            <div
              role="alert"
              className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[var(--err)]/30 bg-[var(--err)]/10 px-3 py-2.5 text-[11.5px] text-[var(--err)]"
            >
              <div className="flex min-w-0 flex-1 items-start gap-2">
                <AlertTriangle size={14} className="mt-0.5 shrink-0" />
                <div className="min-w-0">
                  <div className="font-semibold">{t("dashboard.vpnErrorTitle")}</div>
                  <div className="mt-0.5 break-words text-ink-soft">
                    {failed === tongji ? `${t("dual.tongji")} · ` : ""}
                    {failed.lastError}
                  </div>
                </div>
              </div>
              <Button size="sm" variant="secondary" onClick={() => navigate(ROUTES.setupCampus)}>
                {t("dashboard.vpnErrorAction")}
              </Button>
            </div>
          ) : null}
          {engine?.lastError ? (
            <div className="mt-3 rounded-lg border border-[var(--err)]/25 bg-[var(--err)]/10 px-3 py-2 text-[11.5px] text-[var(--err)]">
              {engine.lastError}
            </div>
          ) : null}
        </div>

        {watermelon ? (
          <WatermelonPower running={running} pose={pose} disabled={operationBusy} onClick={toggle} />
        ) : (
          <button
            type="button"
            onClick={toggle}
            disabled={operationBusy}
            className={cn(
              "group relative flex h-[138px] w-[138px] shrink-0 items-center justify-center rounded-full transition-transform active:scale-[0.97]",
              running ? "animate-pulse-ring" : "",
            )}
            aria-label={running ? t("common.stop") : t("common.start")}
          >
            <span
              className={cn(
                "absolute inset-0 rounded-full border",
                running ? "border-[var(--ok)]/35" : "border-line-strong",
              )}
            />
            <span
              className={cn(
                "absolute inset-[9px] rounded-full border",
                running ? "border-[var(--ok)]/20" : "border-line",
              )}
            />
            <span
              className={cn(
                "flex h-[102px] w-[102px] items-center justify-center rounded-full shadow-md transition-all duration-200",
                running
                  ? "bg-[var(--ok)] text-white hover:brightness-105"
                  : "bg-[var(--brand)] text-[var(--brand-ink)] hover:bg-[var(--brand-strong)]",
                connecting && "opacity-80",
              )}
            >
              {connecting ? (
                <RefreshCw size={28} className="animate-spin" />
              ) : (
                <Power size={30} strokeWidth={2} />
              )}
            </span>
          </button>
        )}
      </div>
    </Card>
  );
}
