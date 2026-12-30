import { Activity, Search } from "lucide-react";
import { useEffect, useState } from "react";

import { outboundTone } from "@/components/features/DiagnosticsPanel";
import { Badge, Card, CardHeader, TextInput } from "@/components/ui";
import { formatBytes } from "@/lib/format";
import { api } from "@/lib/ipc";
import type { LiveHit } from "@/lib/types";
import { useAppStore } from "@/stores/app";

const REFRESH_MS = 2000;
const MAX_ROWS = 200;

/** 当前连接各自命中的规则与走向，数据来自核心本身。 */
export function LiveHits() {
  const t = useAppStore((state) => state.t);
  const running = useAppStore((state) => Boolean(state.engine?.running && state.engine.state === "running"));
  const [rows, setRows] = useState<LiveHit[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [query, setQuery] = useState("");

  useEffect(() => {
    setRows([]);
    setLoaded(false);
    if (!running) return;
    let stopped = false;
    let timer = 0;
    const refresh = async () => {
      if (document.visibilityState === "visible") {
        try {
          const next = await api.liveHits();
          if (stopped) return;
          setRows(next);
          setLoaded(true);
        } catch {
          if (!stopped) setLoaded(true);
        }
      }
      if (!stopped) timer = window.setTimeout(() => void refresh(), REFRESH_MS);
    };
    void refresh();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [running]);

  const needle = query.trim().toLowerCase();
  const matching = rows.filter((row) =>
    [row.target, row.rule, ...row.chain].some((text) => text.toLowerCase().includes(needle)),
  );
  const shown = matching.slice(0, MAX_ROWS);
  const message = !running
    ? t("merge.hitsOffline")
    : !loaded
      ? t("common.loading")
      : rows.length === 0
        ? t("merge.hitsEmpty")
        : matching.length === 0
          ? t("merge.hitsNoMatch")
          : null;

  return (
    <Card>
      <CardHeader
        title={t("merge.hits")}
        subtitle={t("merge.hitsHint")}
        icon={<Activity size={15} />}
        actions={
          running ? (
            <div className="relative w-[240px]">
              <Search size={13} className="absolute left-3 top-1/2 -translate-y-1/2 text-ink-muted" />
              <TextInput
                value={query}
                aria-label={t("merge.hitsSearch")}
                placeholder={t("merge.hitsSearch")}
                onChange={(event) => setQuery(event.target.value)}
                className="pl-8"
              />
            </div>
          ) : null
        }
      />
      {message ? (
        <div className="text-[13px] leading-5 text-ink-muted">{message}</div>
      ) : (
        <div className="scroll-slim max-h-[360px]">
          <table className="w-full table-fixed text-left text-[13px]">
            <thead className="text-[13px] text-ink-muted">
              <tr className="border-b border-line [&>th]:pb-2 [&>th]:pr-3 [&>th]:font-medium">
                <th scope="col" className="w-[24%]">{t("merge.hitsTarget")}</th>
                <th scope="col" className="w-[26%]">{t("merge.matched")}</th>
                <th scope="col">{t("merge.hitsRoute")}</th>
                <th scope="col" className="w-[11%] text-right">{t("merge.hitsConnections")}</th>
                <th scope="col" className="w-[17%] text-right">{t("merge.hitsTraffic")}</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((row) => {
                const rule = row.rule || t("merge.noRules");
                const [group, ...rest] = row.chain;
                return (
                  <tr
                    key={[row.target, row.rule, ...row.chain].join("\n")}
                    className="border-b border-line/60 last:border-0 [&>td]:py-1.5 [&>td]:pr-3"
                  >
                    <td className="truncate font-medium text-ink" title={row.target}>{row.target}</td>
                    <td className="truncate font-mono text-[13px] text-ink-muted" title={rule}>{rule}</td>
                    <td className="truncate text-ink-soft" title={row.chain.join(" → ")}>
                      <Badge tone={outboundTone(group)}>{group}</Badge>
                      {rest.length > 0 ? <span className="ml-1.5 text-[13px]">→ {rest.join(" → ")}</span> : null}
                    </td>
                    <td className="text-right tabular-nums text-ink-soft">{row.connections}</td>
                    <td className="text-right tabular-nums text-ink-muted">
                      <span className="whitespace-nowrap">↓ {formatBytes(row.download)}</span>{" · "}
                      <span className="whitespace-nowrap">↑ {formatBytes(row.upload)}</span>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {matching.length > shown.length ? (
            <div className="pt-2 text-[13px] text-ink-muted">
              {t("merge.hitsMore", { shown: shown.length, total: matching.length })}
            </div>
          ) : null}
        </div>
      )}
    </Card>
  );
}
