import { Clock } from "lucide-react";
import { useMemo } from "react";
import { Badge, EmptyState } from "@/components/ui";
import { useAppStore } from "@/stores/app";

export function AiTimeline({ selectedDomain }: { selectedDomain: string }) {
  const { t, aiExposure, language } = useAppStore();
  const timeline = useMemo(() => {
    const series = aiExposure?.series?.find((s) => s.domain === selectedDomain);
    const segments = series?.segments ?? [];
    if (!series || segments.length === 0) return null;
    const routes = [...new Set(segments.map((segment) => segment.node))];
    const updatedSec = aiExposure?.updatedAt ? Math.floor(new Date(aiExposure.updatedAt).getTime() / 1000) : 0;
    const nowTs = Math.max(
      Number.isFinite(updatedSec) ? updatedSec : 0,
      ...segments.map((segment) => segment.lastTs),
      Math.floor(Date.now() / 1000),
    );
    const startTs = Math.min(...segments.map((segment) => segment.firstTs));
    const span = Math.max(60, nowTs - startTs);
    const width = 640;
    const rowHeight = 30;
    const chartHeight = routes.length * rowHeight + 20;
    const timelineStart = 175;
    const timelineWidth = width - timelineStart - 12;
    const lastSegment = segments[segments.length - 1];
    return {
      series,
      segments,
      routes,
      startTs,
      span,
      width,
      rowHeight,
      chartHeight,
      timelineStart,
      timelineWidth,
      lastSegment,
      recentRecords: series.records.slice(0, 20),
    };
  }, [aiExposure, selectedDomain]);

  return (
    <div className="min-w-0">
      {!timeline ? (
        <EmptyState icon={<Clock size={22} />} title={t("analytics.aiNoRecords")} />
      ) : (
        <>
          <div className="mb-2 flex flex-wrap items-center gap-3 text-[13px] text-ink-muted">
            <Badge tone="brand" className="!text-[13px]">
              {selectedDomain}
            </Badge>
            <span>
              {t("analytics.aiLastRoute")}:{" "}
              <span className="break-all font-mono text-ink">
                {timeline.lastSegment.node ?? t("common.unknown")}
              </span>
            </span>
            <span>
              {t("analytics.aiRouteCount")}: <span className="text-ink">{timeline.routes.length}</span>
            </span>
            <span>
              {t("analytics.aiRecordCount")}: <span className="text-ink">{timeline.series.records.length}</span>
            </span>
          </div>
          <div className="overflow-x-auto">
            <svg
              aria-hidden="true"
              viewBox={`0 0 ${timeline.width} ${timeline.chartHeight}`}
              className="h-auto w-full min-w-[430px]"
            >
              <defs>
                <clipPath id="route-label-clip">
                  <rect width={timeline.timelineStart - 8} height={timeline.chartHeight} />
                </clipPath>
              </defs>
              {timeline.routes.map((node, index) => (
                <g key={JSON.stringify(node)}>
                  <text
                    x={0}
                    y={index * timeline.rowHeight + 14}
                    fontSize="16"
                    fill="var(--ink-soft)"
                    clipPath="url(#route-label-clip)"
                  >
                    {node ?? t("common.unknown")}
                  </text>
                  {timeline.segments
                    .filter((segment) => segment.node === node)
                    .map((segment) => {
                      const x =
                        timeline.timelineStart +
                        ((segment.firstTs - timeline.startTs) / timeline.span) * timeline.timelineWidth;
                      const segmentWidth = Math.max(
                        2,
                        ((segment.lastTs - segment.firstTs) / timeline.span) * timeline.timelineWidth,
                      );
                      return (
                        <rect
                          key={segment.firstTs}
                          x={x}
                          y={index * timeline.rowHeight + 4}
                          width={segmentWidth}
                          height={timeline.rowHeight - 12}
                          rx={2}
                          fill="var(--brand)"
                          opacity={0.85}
                        >
                          <title>
                            {`${node ?? t("common.unknown")}
te(
                              segment.firstTs * 1000,
                            ).toLocaleString(language)} → ${new Date(segment.lastTs * 1000).toLocaleString(language)} · ${t("analytics.aiRecordCount")}: ${segment.count}`}
                          </title>
                        </rect>
                      );
                    })}
                </g>
              ))}
              <line
                x1={timeline.timelineStart}
                x2={timeline.width}
                y1={timeline.chartHeight - 10}
                y2={timeline.chartHeight - 10}
                stroke="var(--line)"
                strokeDasharray="3 4"
              />
              <text x={timeline.timelineStart} y={timeline.chartHeight - 1} fontSize="16" fill="var(--ink-muted)">
                {new Date(timeline.startTs * 1000).toLocaleDateString(language)}
              </text>
              <text
                x={timeline.width - 12}
                y={timeline.chartHeight - 1}
                textAnchor="end"
                fontSize="16"
                fill="var(--ink-muted)"
              >
                {t("analytics.now")}
              </text>
            </svg>
          </div>
          <div className="mt-2 max-h-[150px] space-y-1 overflow-y-auto scroll-slim pr-1">
            {timeline.recentRecords.map((record) => (
              <div
                key={JSON.stringify([record.ts, record.node, record.host])}
                className="grid items-center gap-1 rounded-lg border border-line bg-card px-2.5 py-1 text-[13px] sm:grid-cols-[auto_minmax(0,1fr)_minmax(0,1fr)] sm:gap-3"
              >
                <span className="text-ink-muted">
                  {new Date(record.ts * 1000).toLocaleString(language)}
                </span>
                <span className="break-all font-mono text-ink">
                  {record.node ?? t("common.unknown")}
                </span>
                <span className="break-all font-mono text-ink-muted sm:text-right">
                  {record.host}
                </span>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
