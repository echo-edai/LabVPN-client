import { TechnicalDetails } from "./TechnicalDetails";
import { EnvironmentDetails } from "./EnvironmentDetails";
import { Activity, ExternalLink, Power, ScanLine, ShieldCheck } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

import { Button, Card, CardHeader, TextInput } from "@/components/ui";
import { failureOf } from "@/lib/problems";
import { api } from "@/lib/ipc";
import type { EnvironmentReport } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function EnvironmentPanel() {
  const t = useAppStore((state) => state.t);
  const busy = useAppStore((state) => state.busy);
  const running = useAppStore((state) => state.engine?.running);
  const refresh = useAppStore((state) => state.refresh);
  const disconnect = useAppStore((state) => state.disconnect);
  const [report, setReport] = useState<EnvironmentReport | null>(null);
  const [working, setWorking] = useState("");
  const [message, setMessage] = useState("");
  const [networkCheckedAt, setNetworkCheckedAt] = useState("");
  const [sshHost, setSshHost] = useState("");
  const [sshPort, setSshPort] = useState(22);
  const [sshResult, setSshResult] = useState("");
  const inFlight = useRef(false);
  const alive = useRef(true);

  const inspect = useCallback(async (network = false) => {
    if (inFlight.current) return;
    inFlight.current = true;
    setWorking(network ? "network" : "inspect");
    setMessage("");
    try {
      const result = await api.inspectEnvironment(network);
      if (alive.current && network) setNetworkCheckedAt(result.checkedAt);
      if (alive.current) setReport((previous) => (network ? result : { ...result, checks: previous?.checks ?? [] }));
    } catch (error) {
      if (alive.current) setMessage(failureOf(error).raw);
    } finally {
      inFlight.current = false;
      if (alive.current) setWorking("");
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void inspect();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible" && !useAppStore.getState().busy) void inspect();
    }, 30000);
    return () => {
      alive.current = false;
      window.clearInterval(timer);
    };
  }, [inspect, running]);

  const action = async (name: string, run: () => Promise<unknown>) => {
    if (inFlight.current || busy) return;
    inFlight.current = true;
    setWorking(name);
    setMessage("");
    try {
      const outcome = await run();
      await refresh();
      const result = await api.inspectEnvironment(false);
      if (alive.current) {
        setReport(result);
        if (outcome && typeof outcome === "object" && "ok" in outcome && !outcome.ok) setMessage(failureOf(outcome).raw);
      }
    } catch (error) {
      if (alive.current) setMessage(failureOf(error).raw);
    } finally {
      inFlight.current = false;
      if (alive.current) setWorking("");
    }
  };

  const disabled = Boolean(working || busy);
  const startupPending = report?.startupItems.some((item) => item.disabled !== true);
  return (
    <Card>
      <CardHeader
        title={t("environment.title")}
        subtitle={t("environment.subtitle")}
        icon={<Activity size={16} />}
        actions={
          <Button
            size="sm"
            variant="primary"
            disabled={disabled}
            loading={working === "network"}
            icon={<ScanLine size={13} />}
            onClick={() => void inspect(true)}
          >
            {t("environment.check")}
          </Button>
        }
      />
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          disabled={
            disabled ||
            !report ||
            (report.startupReady && !report.coreRunning && !report.vpnPid && !report.proxyLeasePending)
          }
          loading={working === "disconnect"}
          icon={<Power size={13} />}
          onClick={() => void action("disconnect", disconnect)}
        >
          {t("environment.disconnect")}
        </Button>
        {report?.canDisableStartup ? (
          <Button
            size="sm"
            disabled={disabled || !startupPending}
            loading={working === "startup"}
            icon={<ShieldCheck size={13} />}
            onClick={() => void action("startup", api.disableProxyStartup)}
          >
            {t("environment.disableStartup")}
          </Button>
        ) : null}
        <Button
          size="sm"
          disabled={disabled}
          icon={<ExternalLink size={13} />}
          onClick={() => void action("settings", api.openStartupSettings)}
        >
          {t("environment.startupSettings")}
        </Button>
      </div>
      <p className="mt-3 text-xs leading-5 text-ink-muted">{t("environment.actionHint")}</p>
      <details className="mt-4 rounded-lg border border-line px-3 py-2">
        <summary className="cursor-pointer text-sm font-medium text-ink">{t("environment.sshTitle")}</summary>
        <div className="mt-3 flex flex-wrap items-end gap-3">
          <label className="min-w-48 flex-1 text-sm text-ink-soft">
            {t("environment.sshHost")}
            <TextInput
              className="mt-1"
              value={sshHost}
              placeholder={t("environment.example")}
              onChange={(event) => setSshHost(event.target.value)}
            />
          </label>
          <label className="w-24 text-sm text-ink-soft">
            {t("environment.sshPort")}
            <TextInput
              className="mt-1"
              type="number"
              min={1}
              max={65535}
              value={sshPort}
              onChange={(event) => setSshPort(Number(event.target.value))}
            />
          </label>
          <Button
            disabled={disabled || !sshHost.trim() || sshPort < 1 || sshPort > 65535}
            loading={working === "ssh"}
            onClick={() =>
              void action("ssh", async () => {
                const result = await api.testSsh(sshHost.trim(), sshPort);
                setSshResult(
                  (result.ok ? t("home.pass") : t("environment.failed")) + " · " + t("format.delay", { ms: result.elapsedMs }) + " · " + result.message,
                );
              })
            }
          >
            {t("environment.sshTest")}
          </Button>
        </div>
        <p className="mt-2 text-xs leading-5 text-ink-muted">{t("environment.sshHint")}</p>
        {sshResult ? (
          <p role="status" className="mt-2 break-words text-sm text-ink">
            {sshResult}
          </p>
        ) : null}
      </details>
      <div aria-live="polite" aria-busy={Boolean(working)}>
        {message ? (
          <div className="mt-3 text-sm text-ink">{t("toast.failed")}<TechnicalDetails raw={message} /></div>
        ) : null}
        {report ? (
          <EnvironmentDetails report={report} networkCheckedAt={networkCheckedAt} />
        ) : (
          <p className="mt-4 text-sm text-ink-muted">{t("environment.unknown")}</p>
        )}
      </div>
    </Card>
  );
}
