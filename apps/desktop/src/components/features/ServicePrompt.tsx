import { Button, Modal } from "@/components/ui";
import { useAppStore } from "@/stores/app";

export function ServicePrompt() {
  const { t, permission, system, authorize } = useAppStore();
  const windows = system?.os === "windows";
  return (
    <Modal open={permission} title={t("service.title")} onClose={() => void authorize("cancel")}
      footer={<>
        <Button block variant="primary" onClick={() => void authorize(windows ? "windows" : "install")}>
          {t(windows ? "setup.connect" : "service.installConnect")}
        </Button>
        <Button block onClick={() => void authorize("browser")}>{t(windows ? "issue.browser" : "service.browser")}</Button>
        <Button variant="ghost" size="sm" onClick={() => void authorize("cancel")}>{t("common.cancel")}</Button>
      </>}>
      {t(windows ? "service.windows" : system?.helperInstalled ? "service.repairHint" : "service.installHint")}
    </Modal>
  );
}
