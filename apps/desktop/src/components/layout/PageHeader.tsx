import { Check, Loader2 } from "lucide-react";
import type { ReactNode } from "react";

import { useAppStore } from "@/stores/app";

export function PageHeader({
  title,
  subtitle,
  actions,
  eyebrow,
  showSaveState = false,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  actions?: ReactNode;
  eyebrow?: ReactNode;
  showSaveState?: boolean;
}) {
  const t = useAppStore((state) => state.t);
  const saving = useAppStore((state) => state.saving);
  const lastSavedAt = useAppStore((state) => state.lastSavedAt);

  return (
    <div className="mb-4 flex flex-wrap items-end justify-between gap-4">
      <div className="min-w-0">
        {eyebrow ? (
          <div className="mb-1 text-[13px] font-semibold uppercase tracking-[0.14em] text-brand">
            {eyebrow}
          </div>
        ) : null}
        <h1 className="text-[26px] font-semibold tracking-tight text-ink">{title}</h1>
        {subtitle ? <p className="mt-1 max-w-2xl text-[13px] leading-5 text-ink-muted">{subtitle}</p> : null}
      </div>
      <div className="flex shrink-0 items-center gap-2.5">
        {showSaveState && (saving || lastSavedAt) ? (
          <span role="status" className="inline-flex items-center gap-1.5 rounded-full border border-line bg-card px-2.5 py-1 text-[13px] text-ink-muted">
            {saving ? (
              <>
                <Loader2 size={11} className="animate-spin text-brand" />
                {t("common.saving")}
              </>
            ) : (
              <>
                <Check size={11} className="text-[var(--ok)]" />
                {t("common.autoSaved")}
              </>
            )}
          </span>
        ) : null}
        {actions}
      </div>
    </div>
  );
}
