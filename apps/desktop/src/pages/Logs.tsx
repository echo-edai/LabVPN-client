import { Copy, Eraser, RefreshCw, ScrollText, Search } from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import { PageHeader } from "@/components/layout/PageHeader";
import { Button, Card, EmptyState, Segmented, TextInput, type SegmentedOption } from "@/components/ui";
import { cn } from "@/lib/cn";
import { VpnAnalysis } from "@/components/features/VpnAnalysis";
import { RuntimeDetails } from "@/components/features/RuntimeDetails";
import { CORE_SOURCES, CONN_SOURCES, sourceLabel, levelColor, type LogTab, type ConnFilter } from "@/lib/logs";
import { useAppStore } from "@/stores/app";

export function Logs() {
  const t = useAppStore((state) => state.t);
  const logs = useAppStore((state) => state.logs);
  const loadLogs = useAppStore((state) => state.loadLogs);
  const clearLogs = useAppStore((state) => state.clearLogs);
  const pushToast = useAppStore((state) => state.pushToast);
  const [tab, setTab] = useState<LogTab>("all");
  const [connFilter, setConnFilter] = useState<ConnFilter>("all");
  const [level, setLevel] = useState<"all" | "info" | "warn" | "error">("all");
  const [query, setQuery] = useState("");

  useEffect(() => {
    void loadLogs(500);
    const timer = setInterval(() => void loadLogs(500), 2000);
    return () => clearInterval(timer);
  }, [loadLogs]);

  const tabs: SegmentedOption<LogTab>[] = [
    { value: "all", label: t("logs.tabAll") },
    { value: "vpn", label: t("logs.tabVpn") },
    { value: "conn", label: t("logs.tabConn") },
    { value: "core", label: t("logs.tabCore") },
    { value: "engine", label: t("logs.tabEngine") },
    { value: "other", label: t("logs.tabOther") },
  ];

  const filtered = useMemo(
    () =>
      logs.filter((entry) => {
        if (tab === "vpn" && entry.source !== "vpn") return false;
        if (tab === "conn" && !entry.source.startsWith("conn-")) return false;
        if (tab === "core" && entry.source !== "core") return false;
        if (tab === "engine" && entry.source !== "engine") return false;
        if (
          tab === "other" &&
          ((CORE_SOURCES as readonly string[]).includes(entry.source) ||
            entry.source.startsWith("conn-"))
        ) {
          return false;
        }
        if (
          tab === "conn" &&
          connFilter !== "all" &&
          entry.source !== CONN_SOURCES[connFilter]
        ) {
          return false;
        }
        if (level !== "all" && entry.level !== level) return false;
        if (query && !entry.message.toLowerCase().includes(query.toLowerCase())) return false;
        return true;
      }),
    [logs, tab, connFilter, level, query],
  );

  const reversed = useMemo(() => [...filtered].reverse(), [filtered]);

  const copyAll = async () => {
    const text = filtered
      .map((entry) => `[${entry.ts}] [${entry.level}] [${entry.source}] ${entry.message}`)
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      pushToast("success", t("toast.copied"));
    } catch {
      pushToast("error", t("toast.failed"));
    }
  };

  return (
    <>
      <PageHeader
        title={t("nav.logs")}
        subtitle={t("logs.subtitle")}
        actions={
          <>
            <Button size="sm" variant="secondary" icon={<RefreshCw size={13} />} onClick={() => void loadLogs(500)}>
              {t("common.refresh")}
            </Button>
            <Button size="sm" variant="ghost" icon={<Copy size={13} />} onClick={() => void copyAll()}>
              {t("logs.copy")}
            </Button>
            <Button size="sm" variant="ghost" icon={<Eraser size={13} />} onClick={() => void clearLogs()}>
              {t("logs.clear")}
            </Button>
          </>
        }
      />

      <Card className="p-4">
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <Segmented size="sm" value={tab} onChange={setTab} options={tabs} />
          <span className="text-[13px] text-ink-muted">{t("logs.countUnit", { count: filtered.length })}</span>
        </div>

        {tab === "conn" && (
          <div className="mb-3 flex flex-wrap items-center gap-2 rounded-lg border border-line/60 bg-card-strong/40 px-3 py-2 text-[13px] text-ink-muted">
            <Segmented
              size="sm"
              value={connFilter}
              onChange={setConnFilter}
              options={[
                { value: "all", label: t("logs.connAll") },
                { value: "proxy", label: t("logs.connProxy") },
                { value: "campus", label: t("logs.connCampus") },
                { value: "direct", label: t("logs.connDirect") },
                { value: "ssh", label: t("logs.connSsh") },
              ]}
            />
            <span>{t("logs.connHint")}</span>
          </div>
        )}

        <div className="mb-3 flex flex-wrap items-center gap-2">
          <div className="relative min-w-[180px] flex-1">
            <Search size={13} className="absolute left-3 top-1/2 -translate-y-1/2 text-ink-muted" />
            <TextInput
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("logs.searchPlaceholder")} aria-label={t("logs.searchPlaceholder")}
              className="pl-8"
            />
          </div>
          <Segmented
            value={level}
            onChange={setLevel}
            options={[
              { value: "all", label: t("logs.levelAll") },
              { value: "info", label: t("logs.info") },
              { value: "warn", label: t("logs.warn") },
              { value: "error", label: t("logs.error") },
            ]}
          />
        </div>

        {tab === "vpn" && <VpnAnalysis />}

        {filtered.length === 0 ? (
          <EmptyState icon={<ScrollText size={22} />} title={t("logs.empty")} />
        ) : (
          <div className="scroll-slim max-h-[calc(100vh-320px)] space-y-0.5 overflow-y-auto pr-1 font-mono text-[13px] leading-5">
            {reversed.map((entry) => (
              <div key={entry.id} className="flex gap-2 rounded px-2 py-0.5 hover:bg-card">
                <span className="shrink-0 text-ink-muted">{entry.ts}</span>
                <span className={cn("w-[44px] shrink-0 uppercase", levelColor[entry.level] ?? "text-ink-muted")}>
                  {entry.level}
                </span>
                <span className="w-[86px] shrink-0 truncate text-brand">
                  {sourceLabel(entry.source, t)}
                </span>
                <span className="min-w-0 flex-1 break-words text-ink-soft">{entry.message}</span>
              </div>
            ))}
          </div>
        )}
        <p className="mt-3 text-[13px] leading-relaxed text-ink-muted">{t("logs.retentionHint")}</p>
      </Card>
      <RuntimeDetails />
    </>
  );
}
