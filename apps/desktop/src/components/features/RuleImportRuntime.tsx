import { RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";

import { Button } from "@/components/ui";
import { api } from "@/lib/ipc";
import type { ImportedRulesStatus } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function RuleImportRuntime({ disabled }: { disabled: boolean }) {
  const t = useAppStore((state) => state.t);
  const profile = useAppStore((state) => state.config?.routing.importedRules);
  const engine = useAppStore((state) => state.engine);
  const [status, setStatus] = useState<ImportedRulesStatus | null>(null);
  const [revision, setRevision] = useState(0);
  const running = engine?.running && engine.state === "running";

  useEffect(() => {
    setStatus(null);
    if (!running || disabled) return;
    let ignore = false;
    void api.importedRulesStatus().then(
      (result) => {
        if (!ignore) setStatus(result);
      },
      () => {
        if (!ignore) setStatus({ state: "unavailable", conditions: 0, providers: 0, fallback: null, hits: 0 });
      },
    );
    return () => {
      ignore = true;
    };
  }, [profile, running, engine?.pid, engine?.startedAt, disabled, revision]);

  const state = !running ? (profile ? "offline" : "none") : disabled ? "checking" : status?.state ?? "checking";
  const confirmed = state === "verified" || state === "partial";
  if (state === "none") return null;

  return (
    <div className="mb-3 flex flex-wrap items-start justify-between gap-2 border-b border-line pb-2">
      <div role="status" className="min-w-0 space-y-1 text-xs">
        <p className={state === "verified" ? "font-medium text-[var(--ok)]" : "font-medium text-ink-soft"}>
          {t(`ruleImport.runtime.${state}`)}
        </p>
        {confirmed && status ? (
          <p className="text-ink-muted">
            {t("ruleImport.runtimeDetails", { rules: status.conditions, sets: status.providers, hits: status.hits })}
            {status.fallback ? ` · ${t("ruleImport.fallback", { outlet: t(`ruleImport.outlet.${status.fallback}`) })}` : ""}
          </p>
        ) : null}
      </div>
      {running ? (
        <Button size="sm" variant="ghost" disabled={disabled || state === "checking"} icon={<RefreshCw size={12} />} onClick={() => setRevision((value) => value + 1)}>
          {t("ruleImport.verify")}
        </Button>
      ) : null}
    </div>
  );
}
