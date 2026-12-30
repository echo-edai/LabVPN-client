import { Activity } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui";
import { api } from "@/lib/ipc";
import type { VpnLogAnalysis } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function VpnAnalysis() {
  const { t, pushToast } = useAppStore();
  const [analysis, setAnalysis] = useState<VpnLogAnalysis | null>(null);
  const [analyzing, setAnalyzing] = useState(false);
  const runAnalysis = async () => {
    setAnalyzing(true);
    try {
      const result = await api.analyzeVpnLogs();
      setAnalysis(result);
    } catch {
      pushToast("error", t("logs.analysisFailed"));
    } finally {
      setAnalyzing(false);
    }
  };

  return (
    <div className="mb-3 space-y-2 rounded-lg border border-line/60 bg-card-strong/40 px-3 py-2 text-[13px] leading-relaxed text-ink-muted">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span>{t("logs.vpnHint")}</span>
        <Button
          size="sm"
          variant="secondary"
          icon={<Activity size={13} />}
          loading={analyzing}
          onClick={() => void runAnalysis()}
        >
          {t("logs.analyzeVpn")}
        </Button>
      </div>
      {analysis && (
        <div className="space-y-2 rounded-lg border border-line/70 bg-card/70 p-3 font-sans text-[13px] leading-relaxed text-ink-soft">
          <div className="flex items-center justify-between gap-2">
            <span className="font-medium text-ink">{t("logs.analysisTitle")}</span>
            <button
              type="button"
              className="text-[13px] text-ink-muted hover:text-ink"
              aria-label={t("common.close")} onClick={() => setAnalysis(null)}
            >
              ✕
            </button>
          </div>
          <div>
            {t("logs.analysisSummary", {
              sessions: analysis.sessions,
              ok: analysis.keepaliveOk,
              fail: analysis.keepaliveFail,
              windows: analysis.failureWindows.length,
            })}
          </div>
          <div>
            <div className="mb-0.5 font-medium text-ink">{t("logs.analysisFindings")}</div>
            <ul className="list-disc space-y-0.5 pl-4">
              {analysis.findings.map((finding) => (
                <li key={finding}>{finding}</li>
              ))}
            </ul>
          </div>
          {analysis.topErrors.length > 0 && (
            <div>
              <div className="mb-0.5 font-medium text-ink">{t("logs.analysisTopErrors")}</div>
              <div className="flex flex-wrap gap-1.5">
                {analysis.topErrors.map(([name, count]) => (
                  <span
                    key={name}
                    className="rounded-md border border-line px-1.5 py-0.5 font-mono text-[13px]"
                  >
                    {name} × {count}
                  </span>
                ))}
              </div>
            </div>
          )}
          {analysis.failureWindows.length > 0 && (
            <div>
              <div className="mb-0.5 font-medium text-ink">{t("logs.analysisWindows")}</div>
              <ul className="space-y-0.5 font-mono text-[13px]">
                {analysis.failureWindows.slice(0, 5).map((win) => (
                  <li key={`${win.start}-${win.end}`}>
                    {t("logs.windowDetail", {
                      start: win.start,
                      end: win.end,
                      secs: win.durationSecs,
                      keepalive: win.keepaliveFail,
                      dial: win.dialErrors,
                    })}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
