import { BadgeInfo, CloudDownload, FolderOpen, Info, Link2, RefreshCw, ShieldCheck } from "lucide-react";
import { Link } from "react-router-dom";
import { Button, Card, CardHeader, Row } from "@/components/ui";
import { APP_VERSION, ROUTES } from "@/lib/constants";
import { formatDuration } from "@/lib/format";
import { useAppStore } from "@/stores/app";

export function ResourceSettings() {
  const { t, language, core, system, busy, envelope, refreshSubscription, pushToast, openPath } = useAppStore();
  const currentVersion = system?.appVersion ?? APP_VERSION;
  return (
    <>
      <Card>
        <CardHeader title={t("settings.resources")} icon={<CloudDownload size={15} />} />
        <div className="space-y-3">
          <Button
            size="sm"
            variant="secondary"
            icon={<RefreshCw size={13} />}
            loading={busy === "subscription"}
            onClick={() => void refreshSubscription()}
            block
          >
            {t("settings.refreshSubscription")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<Link2 size={13} />}
            onClick={async () => {
              const json = await useAppStore.getState().exportConfig();
              if (json) {
                try {
                  await navigator.clipboard.writeText(json);
                  pushToast("success", t("toast.copied"));
                } catch {
                  pushToast("error", t("toast.failed"));
                }
              }
            }}
            block
          >
            {t("common.copyConfigJson")}
          </Button>
          <Link to={ROUTES.merge} className="block text-[13px] text-brand hover:underline">
            {t("nav.merge")} →
          </Link>
        </div>
      </Card>
      <Card>
        <CardHeader title={t("settings.paths")} icon={<FolderOpen size={15} />} />
        {[
          { label: t("settings.dataDir"), value: envelope?.paths?.dataDir, target: "data" },
          { label: t("settings.configFile"), value: envelope?.paths?.configFile, target: "data" },
          { label: t("settings.coreDir"), value: envelope?.paths?.coreDir, target: "core" },
          { label: t("settings.logsDir"), value: envelope?.paths?.logsDir, target: "logs" },
        ].map((item) => (
          <div
            key={item.label}
            className="flex items-center justify-between gap-3 border-b border-line py-2 last:border-0"
          >
            <div className="min-w-0">
              <div className="text-[13px] text-ink-soft">{item.label}</div>
              <div className="truncate font-mono text-[13px] text-ink-muted" title={item.value}>
                {item.value ?? "—"}
              </div>
            </div>
            <Button size="sm" variant="ghost" onClick={() => void openPath(item.target)}>
              {t("settings.openDir")}
            </Button>
          </div>
        ))}
      </Card>
      <Card>
        <CardHeader title={t("settings.about")} icon={<BadgeInfo size={15} />} />
        <Row label={t("settings.version")} value={`v${currentVersion}`} mono />
        <Row label={t("settings.coreVersion")} value={core?.version ?? t("common.unknown")} mono />
        <Row
          label={t("settings.uptime")}
          value={formatDuration(system?.appUptimeSecs ?? 0, language)}
        />
        <Row label={t("settings.license")} value={t("common.openSourceLicense")} />
        <div className="mt-3 flex items-start gap-2 rounded-lg border border-line bg-card px-2.5 py-2 text-[13px] text-ink-muted">
          <Info size={12} className="mt-0.5 shrink-0" />
          <span>{t("settings.aboutLicenseNote")}</span>
        </div>
        <div className="mt-2 flex items-start gap-2 rounded-lg border border-[var(--ok)]/20 bg-[var(--ok)]/5 px-2.5 py-2 text-[13px] text-ink-muted">
          <ShieldCheck size={12} className="mt-0.5 shrink-0 text-[var(--ok)]" />
          <span>{t("settings.aboutSecurityNote")}</span>
        </div>
        <div className="mt-2 flex items-center justify-between">
          <span className="font-mono text-[13px] text-ink-muted">{t("prefs.repo")}</span>
          <Link to={ROUTES.dashboard} className="text-[13px] text-brand hover:underline">
            {t("common.backOverview")}
          </Link>
        </div>
      </Card>
    </>
  );
}
