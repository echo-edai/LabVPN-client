import { Gauge, Network, Zap } from "lucide-react";

import { Badge, Button, Card, CardHeader, EmptyState } from "@/components/ui";
import { GROUP } from "@/lib/constants";
import type { MessageKey } from "@/locales";
import { useAppStore } from "@/stores/app";

/** 自动策略说明：让用户理解每个组的用途与是否自动切换。 */
function groupHint(name: string, t: (key: MessageKey) => string): string | undefined {
  if (name === GROUP.tongji) return t("dual.tongji");
  if (name === GROUP.campus) return t("proxyGroup.hintCampus");
  if (name === GROUP.proxy) return t("proxyGroup.hintProxy");
  if (name === GROUP.auto) return t("proxyGroup.hintAuto");
  if (name === GROUP.final) return t("proxyGroup.hintFinal");
  if (name === GROUP.ssh) return t("proxyGroup.hintSsh");
  if (name === GROUP.adblock) return t("proxyGroup.hintAdblock");
  return undefined;
}

export function ProxyGroups({ limit }: { limit?: number }) {
  const t = useAppStore((state) => state.t);
  const groups = useAppStore((state) => state.proxyGroups);
  const running = useAppStore((state) => state.engine?.running ?? false);
  const selectProxy = useAppStore((state) => state.selectProxy);
  const testDelay = useAppStore((state) => state.testProxyDelay);
  const busy = useAppStore((state) => state.busy);
  const testing = busy === "delay";

  // mihomo 内置的 GLOBAL 组仅在 global 模式下使用，规则模式不参与分流，隐藏避免误解
  const usable = groups.filter((group) => group.name !== "GLOBAL");
  const visible = limit ? usable.slice(0, limit) : usable;

  return (
    <Card>
      <CardHeader
        title={t("dashboard.proxyGroups")}
        subtitle={t("dashboard.proxyGroupsCount", { count: usable.length })}
        icon={<Network size={15} />}
        actions={
          <Button size="sm" variant="ghost" icon={<Zap size={12} />} disabled={!running || Boolean(busy)} loading={testing} onClick={() => void testDelay()}>
            {t("common.test")}
          </Button>
        }
      />
      {!running ? (
        <EmptyState icon={<Gauge size={22} />} title={t("status.disconnected")} hint={t("mode.systemProxyHint")} />
      ) : (
        <div className="space-y-2">
          {visible.map((group) => {
            const hint = groupHint(group.name, t);
            const campus = group.name === GROUP.campus || group.name === GROUP.tongji;
            return (
              <div
                key={group.name}
                className="flex items-center gap-3 rounded-xl border border-line bg-card px-3 py-2.5"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[13px] font-medium text-ink">{group.name}</span>
                    <Badge tone="muted" className="!px-1.5 !py-0 !text-[13px]">
                      {group.kind}
                    </Badge>
                  </div>
                  <div className="mt-0.5 truncate text-[13px] text-ink-muted">
                    {hint ?? group.now ?? "—"}
                  </div>
                  {campus ? (
                    <div className="mt-0.5 truncate text-[13px] text-ink-muted">
                      {t("proxyGroup.currentOutlet", { name: group.now ?? "—" })}
                    </div>
                  ) : null}
                </div>
                {campus ? (
                  <Badge tone="ok" className="shrink-0">{t("proxyGroup.autoBadge")}</Badge>
                ) : group.kind === "Selector" ? (
                  <select aria-label={group.name}
                    className="input h-8 w-[190px] shrink-0 !py-0 text-[13px]"
                    value={group.now ?? ""}
                    onChange={(event) => void selectProxy(group.name, event.target.value)}
                  >
                    {group.all.map((item) => (
                      <option key={item} value={item}>
                        {item}
                      </option>
                    ))}
                  </select>
                ) : (
                  <span className="shrink-0 font-mono text-[13px] text-[var(--ok)]">
                    {group.delay ? t("format.delay", { ms: group.delay }) : "—"}
                  </span>
                )}
              </div>
            );
          })}
        </div>
      )}
    </Card>
  );
}
