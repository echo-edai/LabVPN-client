import { ShieldCheck } from "lucide-react";
import { Badge, Button, Card, CardHeader } from "@/components/ui";
import { APP_VERSION } from "@/lib/constants";
import { useAppStore } from "@/stores/app";

export function ServiceSettings() {
  const { t, system, engine, installHelper, uninstallHelper, busy, startHelperElevated } = useAppStore();
  const currentVersion = system?.appVersion ?? APP_VERSION;
  const rawHelperVersion = system?.helperVersion?.trim() ?? "";
  const formattedHelperVersion = rawHelperVersion
    ? rawHelperVersion.startsWith("v")
      ? rawHelperVersion
      : `v${rawHelperVersion}`
    : "—";
  const helperMismatch = Boolean(
    system?.helperInstalled &&
      rawHelperVersion &&
      rawHelperVersion.replace(/^v/i, "") !== currentVersion.replace(/^v/i, ""),
  );
  // Windows 不安装系统服务，特权服务按需启动、随主程序退出
  const helperOnDemand = system?.os === "windows";
  return (
    <Card>
      <CardHeader
        title={t("settings.helper")}
        icon={<ShieldCheck size={15} />}
        actions={
          <Badge tone={system?.helperRunning ? "ok" : system?.helperInstalled ? "warn" : "muted"}>
            {system?.helperRunning
              ? t("settings.helperRunning")
              : system?.helperInstalled
                ? t("common.configured")
                : t(helperOnDemand ? "settings.helperStopped" : "status.helperMissing")}
          </Badge>
        }
      />
      <p className="text-[13px] leading-5 text-ink-muted">
        {t(helperOnDemand ? "settings.helperDescOnDemand" : "settings.helperDesc")}
      </p>
      <div className="mt-3 grid grid-cols-2 gap-2 text-[13px]">
        <div className="rounded-lg border border-line bg-card px-2.5 py-1.5">
          <div className="text-ink-muted">{t("settings.helperVersion")}</div>
          <div className="font-mono text-ink-soft">{formattedHelperVersion}</div>
        </div>
        <div className="rounded-lg border border-line bg-card px-2.5 py-1.5">
          <div className="text-ink-muted">{t("settings.controllerPort")}</div>
          <div className="font-mono text-ink-soft">{engine?.controllerPort ?? "—"}</div>
        </div>
      </div>
      {helperMismatch ? (
        <div className="mt-2.5 rounded-lg border border-[var(--warn)]/30 bg-[var(--warn)]/10 px-2.5 py-1.5 text-[13px] text-[var(--warn)]">
          {t("settings.helperMismatch", { helper: formattedHelperVersion, app: currentVersion })}
        </div>
      ) : null}
      <div className="mt-3 flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="secondary"
          disabled={
            Boolean(busy) ||
            Boolean(engine?.running) ||
            (helperOnDemand && system?.helperRunning && !helperMismatch)
          }
          loading={busy === "helper"}
          onClick={() => void installHelper()}
        >
          {t(
            helperOnDemand && !helperMismatch
              ? "settings.helperStart"
              : system?.helperInstalled
                ? "settings.helperUpdate"
                : "settings.helperInstall",
          )}
        </Button>
        {helperOnDemand ? null : (
          <Button
            size="sm"
            variant="secondary"
            disabled={Boolean(busy) || Boolean(engine?.running)}
            onClick={() => void startHelperElevated()}
          >
            {t("settings.helperElevated")}
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          disabled={
            Boolean(busy) || Boolean(engine?.running) || (helperOnDemand && !system?.helperRunning)
          }
          onClick={() => void uninstallHelper()}
        >
          {t(helperOnDemand ? "settings.helperStop" : "settings.helperUninstall")}
        </Button>
      </div>
      {system?.portConflicts?.length ? (
        <div className="mt-3 space-y-1">
          {system.portConflicts.map((conflict, index) => (
            <div key={index} className="text-[13px] text-[var(--warn)]">
              · {conflict}
            </div>
          ))}
        </div>
      ) : null}
    </Card>
  );
}
