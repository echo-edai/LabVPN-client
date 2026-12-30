import { ArrowDownToLine, FileDown, RefreshCw, RotateCcw } from "lucide-react";
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { EngineSettings } from "@/components/features/EngineSettings";
import { Preferences } from "@/components/features/Preferences";
import { ResourceSettings } from "@/components/features/ResourceSettings";
import { ServiceSettings } from "@/components/features/ServiceSettings";
import { WatermelonDay } from "@/components/features/Watermelon";
import { PageHeader } from "@/components/layout/PageHeader";
import { Button, Card, Modal, Row, Switch } from "@/components/ui";
import { APP_VERSION, ROUTES } from "@/lib/constants";
import { useAppStore } from "@/stores/app";

export function Settings() {
  const { t, update, language, system, themePreset, config, busy, resetConfig, patchConfig, exportDiagnostics,
    skipUpdate, checkUpdate, downloadUpdate, updateDownloading, updateChecking } = useAppStore();
  const [resetOpen, setResetOpen] = useState(false);
  const navigate = useNavigate();
  if (!config) return null;
  const currentVersion = system?.appVersion ?? APP_VERSION;
  return (
    <>
      <PageHeader title={t("nav.settings")} showSaveState />
      <div className="space-y-4">
        <Preferences />
        <Card>
          <h2>{t("prefs.updates")}</h2>
          <Row label={t("settings.version")} value={`v${currentVersion}`} mono />
          <Row
            label={t("settings.latestVersion")}
            value={
              update
                ? `v${update.latest}${
                    update.hasUpdate
                      ? ""
                      : language === "zh-CN"
                        ? `（${t("update.upToDate")}）`
                        : ` (${t("update.upToDate")})`
                  }`
                : t("update.notChecked")
            }
            mono
          />
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="secondary"
              icon={<RefreshCw size={12} />}
              loading={updateChecking}
              onClick={() => void checkUpdate(true)}
            >
              {t("update.check")}
            </Button>
            {update?.hasUpdate ? (
              <Button
                size="sm"
                variant="primary"
                loading={updateDownloading}
                icon={<ArrowDownToLine size={12} />}
                onClick={() => void downloadUpdate()}
              >
                {updateDownloading
                  ? t("update.downloading")
                  : update.downloadUrl && update.assetName
                    ? t("update.downloadInstall")
                    : t("update.download")}
              </Button>
            ) : null}
            {config.update.skippedVersion ? (
              <Button size="sm" variant="ghost" onClick={() => void skipUpdate("")}>
                {t("update.resume", { version: config.update.skippedVersion })}
              </Button>
            ) : null}
          </div>
          <div className="mt-3">
            <Switch
              checked={config.update.autoCheck}
              onChange={(autoCheck) =>
                void patchConfig((current) => ({ ...current, update: { ...current.update, autoCheck } }))
              }
              label={t("update.autoCheck")}
              description={t("update.autoCheckHint")}
            />
          </div>
        </Card>
        <Card className="space-y-3">
          <h2>{t("prefs.help")}</h2>
          <div className="flex flex-wrap gap-3">
            <Button disabled={Boolean(busy)} icon={<FileDown size={16} />} onClick={() => void exportDiagnostics()}>
              {t("settings.diagnostics")}
            </Button>
            <Button variant="ghost" disabled={Boolean(busy)} icon={<RotateCcw size={16} />} onClick={() => setResetOpen(true)}>
              {t("settings.reset")}
            </Button>
          </div>
        </Card>
        <details className="fold">
          <summary>{t("prefs.advanced")}</summary>
          <EngineSettings />
          <div className="grid grid-cols-2 items-start gap-4">
            <ServiceSettings />
            <ResourceSettings />
          </div>
          {themePreset === "watermelon" && <WatermelonDay />}
          <p className="muted">{t("settings.cleanLaunchHint")}</p>
        </details>
      </div>
      <Modal
        open={resetOpen}
        title={t("settings.reset")}
        onClose={() => setResetOpen(false)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setResetOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              loading={busy === "reset"}
              onClick={async () => {
                const ok = await resetConfig();
                setResetOpen(false);
                if (ok) navigate(ROUTES.wizard, { replace: true });
              }}
            >
              {t("common.confirm")}
            </Button>
          </>
        }
      >
        {t("settings.resetHint")} {t("settings.resetConfirmExtra")}
      </Modal>
    </>
  );
}
