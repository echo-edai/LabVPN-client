import { useLocation, useNavigate } from "react-router-dom";
import { ROUTES } from "@/lib/constants";
import { RefreshCw } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";

import { UpdateDialog } from "@/components/features/UpdateDialog";
import { Sidebar } from "@/components/layout/Sidebar";
import { Button } from "@/components/ui";
import { useAppStore } from "@/stores/app";

export function AppShell({ children }: { children: ReactNode }) {
  const navigate = useNavigate();
  const { pathname, hash } = useLocation();
  const content = useRef<HTMLElement>(null);
  useEffect(() => {
    if (hash) return;
    content.current?.firstElementChild?.scrollTo(0, 0);
    content.current?.focus({ preventScroll: true });
  }, [pathname, hash]);
  const t = useAppStore((state) => state.t);
  const needsApply = useAppStore((state) => state.needsApply);
  const busy = useAppStore((state) => state.busy);
  const applyConfig = useAppStore((state) => state.applyConfig);

  return (
    <div className="flex h-full w-full overflow-hidden">
      <a className="sr-only z-50 bg-bg-elev p-3 focus:not-sr-only focus:absolute" href="#content">{t("common.skipNav")}</a>
      <Sidebar />
      <main id="content" ref={content} tabIndex={-1} className="relative min-w-0 flex-1 overflow-hidden">
        <div className="scroll-slim h-full overflow-y-auto">
          <div className="page-body mx-auto w-full max-w-[1120px] px-7 pb-8 pt-6">
            {needsApply ? (
              <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-2.5 text-xs text-ink">
                <span className="text-ink-soft">{t("common.pendingApply")}</span>
                <Button
                  size="sm"
                  variant="secondary"
                  icon={<RefreshCw size={12} />}
                  disabled={Boolean(busy)} loading={busy === "apply"}
                  onClick={() => { navigate(ROUTES.dashboard); void applyConfig(); }}
                >
                  {t("common.applyNow")}
                </Button>
              </div>
            ) : null}
            {children}
          </div>
        </div>
      </main>
      <UpdateDialog />
    </div>
  );
}
