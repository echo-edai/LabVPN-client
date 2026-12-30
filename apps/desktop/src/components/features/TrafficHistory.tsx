import { Activity, ShieldCheck } from "lucide-react";
import { useMemo } from "react";
import { Badge, Card, CardHeader, EmptyState } from "@/components/ui";
import { relativeTime } from "@/lib/format";
import { useAppStore } from "@/stores/app";

const CATEGORY_COLORS: Record<string, string> = {
  school: "var(--ok)",
  overseas: "var(--brand)",
  direct: "var(--accent)",
  ssh: "var(--warn)",
  other: "var(--ink-muted)",
};

export function TrafficHistory() {
  const { t, analytics, language } = useAppStore();
  const categories = useMemo(
    () =>
      [
        { key: "school", label: t("analytics.school") },
        { key: "overseas", label: t("analytics.overseas") },
        { key: "direct", label: t("analytics.direct") },
        { key: "ssh", label: t("analytics.ssh") },
        { key: "other", label: t("analytics.other") },
      ] as const,
    [t, language],
  );

  const buckets = analytics?.buckets ?? [];
  const chart = useMemo(() => {
    if (buckets.length === 0) return null;
    const maxValue = Math.max(
      1,
      ...buckets.map((bucket) =>
        categories.reduce((sum, category) => sum + bucket[category.key].up + bucket[category.key].down, 0),
      ),
    );
    const width = 900;
    const height = 150;
    return buckets.map((bucket, index) => {
      const x = (width / buckets.length) * index + 1;
      let cursor = height;
      const segments = categories.map((category) => {
        const value = bucket[category.key].up + bucket[category.key].down;
        const barHeight = maxValue === 0 ? 0 : (value / maxValue) * (height - 12);
        const y = cursor - barHeight;
        cursor = y;
        return { key: category.key, y, height: barHeight };
      });
      return { x, segments };
    });
  }, [buckets, categories]);

  const { proxyIps, directIps } = useMemo(() => {
    const egress = analytics?.egress ?? [];
    return {
      proxyIps: egress.filter((item) => item.route === "proxy").slice(-5).reverse(),
      directIps: egress.filter((item) => item.route === "direct").slice(-4).reverse(),
    };
  }, [analytics?.egress]);

  return (
    <div className="mt-4 grid grid-cols-1 gap-4 xl:grid-cols-3">
      <Card className="xl:col-span-2">
        <CardHeader title={t("analytics.trafficTrend")} subtitle={t("analytics.trafficHint")} icon={<Activity size={15} />} />
        {chart && chart.length > 0 ? (
          <>
            <svg viewBox={`0 0 900 160`} className="h-[170px] w-full" preserveAspectRatio="none">
              {[0.25, 0.5, 0.75].map((ratio) => (
                <line key={ratio} x1="0" x2="900" y1={150 * ratio} y2={150 * ratio} stroke="var(--line)" strokeDasharray="3 5" />
              ))}
              {chart.map((bar, index) => (
                <g key={index}>
                  {bar.segments.map((segment) => (
                    <rect
                      key={segment.key}
                      x={bar.x}
                      y={segment.y}
                      width={Math.max(1.5, 900 / chart.length - 3)}
                      height={segment.height}
                      fill={CATEGORY_COLORS[segment.key]}
                      opacity={0.85}
                      rx={1}
                    />
                  ))}
                </g>
              ))}
            </svg>
            <div className="mt-2 flex flex-wrap gap-3 text-[13px] text-ink-muted">
              {categories.map((category) => (
                <span key={category.key} className="inline-flex items-center gap-1">
                  <span className="h-1.5 w-1.5 rounded-full" style={{ background: CATEGORY_COLORS[category.key] }} />
                  {category.label}
                </span>
              ))}
              <span className="ml-auto">
                {analytics?.granularity === "hour" ? t("analytics.perHour") : t("analytics.perDay")}
              </span>
            </div>
          </>
        ) : (
          <EmptyState icon={<Activity size={22} />} title={t("analytics.noData")} hint={t("analytics.noDataHint")} />
        )}
      </Card>

      <Card>
        <CardHeader title={t("analytics.egressTitle")} subtitle={t("analytics.egressHint")} icon={<ShieldCheck size={15} />} />
        <div className="space-y-3">
          <div>
            <div className="text-[13px] font-medium text-ink-soft">{t("analytics.directIp")}</div>
            <div className="mt-1 space-y-1">
              {directIps.map((item) => (
                <div key={`${item.ts}-${item.ip}`} className="flex items-center justify-between text-[13px]">
                  <span className="font-mono text-ink">{item.ip}</span>
                  <span className="text-ink-muted">{relativeTime(new Date(item.ts * 1000).toISOString(), language)}</span>
                </div>
              ))}
              {directIps.length === 0 ? <div className="text-[13px] text-ink-muted">—</div> : null}
            </div>
          </div>
          <div>
            <div className="text-[13px] font-medium text-ink-soft">{t("analytics.proxyIp")}</div>
            <div className="mt-1 space-y-1">
              {proxyIps.map((item) => (
                <div key={`${item.ts}-${item.ip}`} className="flex items-center justify-between gap-2 text-[13px]">
                  <span className="truncate font-mono text-ink">{item.ip}</span>
                  <span className="shrink-0 text-ink-muted">{relativeTime(new Date(item.ts * 1000).toISOString(), language)}</span>
                </div>
              ))}
              {proxyIps.length === 0 ? <div className="text-[13px] text-ink-muted">—</div> : null}
            </div>
          </div>
          <div>
            <div className="text-[13px] font-medium text-ink-soft">{t("analytics.campusTimeline")}</div>
            <div className="mt-1 flex flex-wrap gap-1">
              {(analytics?.campus ?? []).slice(-8).map((point) => (
                <Badge key={point.ts} tone={point.onCampus ? "ok" : "muted"}>
                  {point.onCampus ? t("status.onCampus") : t("status.offCampus")}
                </Badge>
              ))}
              {(analytics?.campus ?? []).length === 0 ? <span className="text-[13px] text-ink-muted">—</span> : null}
            </div>
          </div>
        </div>
      </Card>
    </div>
  );
}
