import { Activity, Cpu, Globe2, GraduationCap, RefreshCw, TerminalSquare } from "lucide-react";
import { useEffect, useMemo } from "react";
import { AiExposure } from "@/components/features/AiExposure";
import { TrafficChart } from "@/components/features/TrafficChart";
import { TrafficHistory } from "@/components/features/TrafficHistory";
import { PageHeader } from "@/components/layout/PageHeader";
import { Badge, Button, Card, Progress, Segmented } from "@/components/ui";
import { formatBytes, relativeTime } from "@/lib/format";
import { useAppStore } from "@/stores/app";

type Range = "24h" | "7d" | "30d";

export function Analytics() {
  const { t, analytics, language, engine, analyticsRange: range, loadAnalytics, loadAiExposure } = useAppStore();
  useEffect(() => {
    void loadAnalytics();
    void loadAiExposure();
  }, [loadAnalytics, loadAiExposure]);

  const totals = analytics?.totals;
  const grand = useMemo(
    () =>
      totals
        ? Object.values(totals).reduce((sum, category) => sum + category.up + category.down, 0)
        : 0,
    [totals],
  );

  return (
    <>
      <PageHeader
        title={t("nav.analytics")}
        subtitle={t("analytics.subtitle")}
        actions={
          <div className="flex items-center gap-2">
            <Badge tone={engine?.running ? "ok" : "muted"} icon={<Activity size={11} />}>
              {engine?.running ? t("analytics.sampling") : t("status.disconnected")}
            </Badge>
            <Button size="sm" variant="secondary" icon={<RefreshCw size={12} />} onClick={() => void loadAnalytics()}>
              {t("common.refresh")}
            </Button>
          </div>
        }
      />

      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <Segmented
          value={range}
          onChange={(value) => {
            void loadAnalytics(value as Range);
            void loadAiExposure(value as Range);
          }}
          options={[
            { value: "24h", label: t("analytics.range24h") },
            { value: "7d", label: t("analytics.range7d") },
            { value: "30d", label: t("analytics.range30d") },
          ]}
        />
        <div className="text-[13px] text-ink-muted">
          {t("analytics.localOnly")}
          {analytics ? ` · ${t("analytics.updatedAt")} ${relativeTime(analytics.updatedAt, language)}` : ""}
        </div>
      </div>

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        {[
          { key: "school", label: t("analytics.school"), icon: GraduationCap, color: "var(--ok)" },
          { key: "overseas", label: t("analytics.overseas"), icon: Globe2, color: "var(--brand)" },
          { key: "direct", label: t("analytics.direct"), icon: Cpu, color: "var(--accent)" },
          { key: "ssh", label: t("analytics.ssh"), icon: TerminalSquare, color: "var(--warn)" },
        ].map((item) => {
          const value = totals ? totals[item.key as keyof typeof totals] : { up: 0, down: 0 };
          const total = value.up + value.down;
          return (
            <Card key={item.key} className="p-3.5">
              <div className="flex items-center gap-2 text-[13px] text-ink-muted">
                <item.icon size={13} style={{ color: item.color }} />
                {item.label}
              </div>
              <div className="mt-1.5 text-[20px] font-semibold tracking-tight text-ink">{formatBytes(total)}</div>
              <div className="mt-2">
                <Progress ratio={grand > 0 ? total / grand : 0} tone="brand" />
              </div>
            </Card>
          );
        })}
      </div>

      <div className="mt-4 space-y-4">
        <TrafficChart />
        <TrafficHistory />
        <AiExposure />
      </div>
    </>
  );
}
