import { RefreshCw } from "lucide-react";
import type { ReactNode } from "react";

import { UpdateDialog } from "@/components/features/UpdateDialog";
import { Sidebar } from "@/components/layout/Sidebar";
import { Button, ToastHost } from "@/components/ui";
import { useAppStore } from "@/stores/app";

export function AppShell({ children }: { children: ReactNode }) {
  const t = useAppStore((state) => state.t);
  const needsApply = useAppStore((state) => state.needsApply);
  const busy = useAppStore((state) => state.busy);
  const applyConfig = useAppStore((state) => state.applyConfig);

  return (
    <div className="flex h-full w-full overflow-hidden">
      <Sidebar />
      <main className="relative flex-1 overflow-hidden">
        <div className="scroll-slim h-full overflow-y-auto">
          <div className="mx-auto w-full max-w-[1160px] px-7 pb-10 pt-6">
            {needsApply ? (
              <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-2.5 text-xs text-ink">
                <span className="text-ink-soft">{t("common.pendingApply")}</span>
                <Button
                  size="sm"
                  variant="primary"
                  icon={<RefreshCw size={12} />}
                  loading={busy === "apply"}
                  onClick={() => void applyConfig()}
                >
                  {t("common.applyNow")}
                </Button>
              </div>
            ) : null}
            {children}
          </div>
        </div>
      </main>
      <ToastHost />
      <UpdateDialog />
    </div>
  );
}
