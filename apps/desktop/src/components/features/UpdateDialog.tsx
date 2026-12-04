import { ArrowDownToLine, ExternalLink, Sparkles } from "lucide-react";

import { Button, Modal } from "@/components/ui";
import { useAppStore } from "@/stores/app";

/** 应用内更新提示：展示最新版本与发布说明，支持一键下载打开安装包或前往发布页。 */
export function UpdateDialog() {
  const t = useAppStore((state) => state.t);
  const open = useAppStore((state) => state.updateDialogOpen);
  const update = useAppStore((state) => state.update);
  const downloading = useAppStore((state) => state.updateDownloading);
  const close = useAppStore((state) => state.closeUpdateDialog);
  const skip = useAppStore((state) => state.skipUpdate);
  const downloadUpdate = useAppStore((state) => state.downloadUpdate);
  const openPath = useAppStore((state) => state.openPath);

  if (!update || !update.hasUpdate) return null;

  const hasInstaller = Boolean(update.downloadUrl && update.assetName);
  const notes = (update.notes ?? "").trim();
  const published = update.publishedAt
    ? new Date(update.publishedAt).toLocaleString()
    : null;

  return (
    <Modal
      open={open}
      title={
        <span className="flex items-center gap-2">
          <Sparkles size={15} className="text-[var(--brand)]" />
          {t("update.dialogTitle", { version: update.latest })}
        </span>
      }
      onClose={close}
      footer={
        <>
          <Button size="sm" variant="ghost" onClick={() => void skip(update.latest)}>
            {t("update.skip")}
          </Button>
          <Button size="sm" variant="secondary" onClick={close}>
            {t("update.later")}
          </Button>
          <Button
            size="sm"
            variant="primary"
            loading={downloading}
            icon={<ArrowDownToLine size={13} />}
            onClick={() => void downloadUpdate()}
          >
            {downloading
              ? t("update.downloading")
              : hasInstaller
                ? t("update.downloadInstall")
                : t("update.download")}
          </Button>
        </>
      }
    >
      <div className="space-y-2.5">
        <p>
          {t("update.dialogBody", { current: update.current, latest: update.latest })}
        </p>
        {published ? (
          <p className="text-[11px] text-ink-muted">
            {t("update.publishedAt", { date: published })}
            {update.prerelease ? ` · ${t("update.prerelease")}` : ""}
          </p>
        ) : null}
        {notes ? (
          <pre className="scroll-slim max-h-56 overflow-y-auto whitespace-pre-wrap rounded-lg border border-line bg-card p-2.5 font-mono text-[10.5px] leading-4 text-ink-soft">
            {notes}
          </pre>
        ) : null}
        <button
          type="button"
          onClick={() => void openPath(update.releaseUrl)}
          className="inline-flex items-center gap-1 text-[11px] text-brand hover:underline"
        >
          <ExternalLink size={11} />
          {t("update.releasePage")}
        </button>
      </div>
    </Modal>
  );
}
