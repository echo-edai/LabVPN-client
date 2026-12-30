import { Badge } from "@/components/ui";
import type { EnvironmentReport } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function EnvironmentDetails({ report, networkCheckedAt }: { report: EnvironmentReport; networkCheckedAt: string }) {
  const { t, language } = useAppStore();
  return (
    <>
      <div className="mt-4 flex flex-wrap gap-2">
        <Badge tone={report.startupReady ? "ok" : "warn"}>
          {t(report.startupReady ? "environment.ready" : "environment.recovering")}
        </Badge>
        <Badge tone={report.coreAlive ? "ok" : report.coreRunning ? "err" : "muted"}>
          {t("environment.core")}:{" "}
          {report.coreAlive
            ? t("environment.apiOk")
            : report.coreRunning
              ? t("environment.noResponse")
              : t("environment.stopped")}
          {report.corePid ? " · " + t("environment.pid", { pid: report.corePid }) : ""}
        </Badge>
        <Badge tone={report.vpnPid ? "info" : "muted"}>
          {t("environment.vpnState")} · {report.vpnState}
          {report.vpnPid ? " · " + t("environment.pid", { pid: report.vpnPid }) : ""}
        </Badge>
        <Badge tone="muted">
          {t("environment.autostart")}: {t(report.autostart ? "environment.enabled" : "environment.disabled")}
        </Badge>
      </div>
      <p className="mt-3 text-xs text-ink-muted">
        {t("environment.checkedAt")}: {new Date(report.checkedAt).toLocaleString(language)}
      </p>
      {networkCheckedAt ? (
        <p className="mt-3 text-xs text-ink-muted">
          {t("environment.networkCheckedAt")}: {new Date(networkCheckedAt).toLocaleString(language)}
        </p>
      ) : null}
      {report.checks.length ? (
        <div className="mt-3 grid gap-3 md:grid-cols-2">
          {report.checks.map((check) => (
            <div key={check.name} className="rounded-lg border border-line p-3 text-sm">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span>
                  {t(
                    check.name === "systemRoute"
                      ? "environment.systemRoute"
                      : check.name === "campusDns"
                        ? "environment.campusDns"
                        : "environment.mixedProxy",
                  )}
                </span>
                <Badge tone={check.ok === null ? "muted" : check.ok ? "ok" : "err"}>
                  {check.ok === null
                    ? t("environment.skipped")
                    : `${check.ok ? t("home.pass") : t("environment.failed")} · ${t("format.delay", { ms: check.elapsedMs })}`}
                </Badge>
              </div>
              <p className="mt-2 break-words text-xs leading-5 text-ink-muted">{check.detail}</p>
            </div>
          ))}
        </div>
      ) : (
        <p className="mt-3 text-xs leading-5 text-ink-muted">{t("environment.notTested")}</p>
      )}
      {report.warnings.map((warning) => (
        <p key={warning} className="mt-2 text-sm text-warn">
          {warning}
        </p>
      ))}
      <details className="mt-4 rounded-lg border border-line px-3 py-2">
        <summary className="cursor-pointer text-sm font-medium text-ink">{t("environment.details")}</summary>
        <div className="mt-3 space-y-3 text-sm leading-6 text-ink-soft">
          <div>
            <p className="font-medium">{t("environment.processes")}</p>
            <p className="break-words">{report.proxies.join(" / ") || t("environment.noneDetected")}</p>
          </div>
          <div>
            <p className="font-medium">{t("environment.settings")}</p>
            {report.proxySettings.map((line) => (
              <p className="break-words font-mono text-xs" key={line}>
                {line}
              </p>
            ))}
          </div>
          <div>
            <p className="font-medium">{t("environment.startupItems")}</p>
            {report.startupItems.map((item) => (
              <p className="break-words font-mono text-xs" key={item.domain + item.label}>
                {item.label}:{" "}
                {t(
                  item.disabled === true
                    ? "environment.disabled"
                    : item.disabled === false
                      ? "environment.enabled"
                      : "environment.unknown",
                )}
              </p>
            ))}
            <p className="mt-1 text-xs text-ink-muted">{t("environment.coverage")}</p>
          </div>
          <p className="break-words">
            {t("environment.variables")}: {report.environmentKeys.join(", ") || "—"}
          </p>
        </div>
      </details>
    </>
  );
}
