import { CloudDownload, GraduationCap, Play, TerminalSquare } from "lucide-react";
import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { DiagnosticsPanel } from "@/components/features/DiagnosticsPanel";
import { LiveHits } from "@/components/features/LiveHits";
import { RuleImportPanel } from "@/components/features/RuleImportPanel";
import { PageHeader } from "@/components/layout/PageHeader";
import { ProxyGroups } from "@/components/features/ProxyGroups";
import { RuleSettings } from "@/components/features/RuleSettings";
import { RuleSummary } from "@/components/features/RuleSummary";
import { Badge, Button, Card } from "@/components/ui";
import { PROTOCOL_LABELS } from "@/lib/campus";
import { ROUTES } from "@/lib/constants";
import { cn } from "@/lib/cn";
import type { ImportedRuleProfile } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function Merge() {
  const { t, config, patchConfig, busy, engine, requestConnection } = useAppStore();
  const navigate = useNavigate();
  const [importDraft, setImportDraft] = useState<ImportedRuleProfile | null>();
  const savedProfile = config?.routing.importedRules ?? null;
  const importedRules = importDraft === undefined ? savedProfile : importDraft;

  async function saveAndApplyRules() {
    const ok = await patchConfig((current) => ({
      ...current, ui: { ...current.ui, setupCompleted: true, setupStep: 4 },
      routing: { ...current.routing, importedRules },
    }));
    if (ok) {
      navigate(ROUTES.dashboard);
      requestConnection();
    }
    return ok;
  }

  if (!config) return null;

  const subscriptionConfigured = config.subscription.enabled && Boolean(config.subscription.url);
  const vpnConfigured =
    config.campusVpn.enabled &&
    (!config.campusVpn.managed
      ? config.campusVpn.socksPort > 0
      : config.campusVpn.protocol === "atrust"
        ? Boolean(config.campusVpn.server.trim())
        : Boolean(config.campusVpn.username.trim()));
  const sshConfigured =
    config.sshProxy.enabled && config.sshProxy.routes.some((route) => route.value.trim());

  return (
    <>
      <PageHeader title={t("nav.merge")}
        subtitle={t("merge.subtitle")}
        showSaveState
        actions={
          <Button
            size="sm"
            variant="primary"
            icon={<Play size={13} />}
            onClick={() => void saveAndApplyRules()}
            disabled={!!busy} loading={busy === "save" || busy === "connect" || busy === "apply"}
          >
            {engine?.running ? t("merge.apply") : t("merge.applyAndConnect")}
          </Button>
        }
      />

      <div className="mb-5 grid grid-cols-1 gap-3 sm:grid-cols-3">
        {[
          {
            title: t("dashboard.subscriptionCard"),
            icon: CloudDownload,
            ok: subscriptionConfigured,
            detail: subscriptionConfigured
              ? t("common.nodesUnit", { count: config.subscription.proxyCount ?? 0 })
              : t("common.notConfigured"),
            to: ROUTES.setupSubscription,
          },
          {
            title: t("dashboard.vpnCard"),
            icon: GraduationCap,
            ok: vpnConfigured,
            detail: vpnConfigured
              ? config.campusVpn.managed
                ? t("merge.gateway", { protocol: t(PROTOCOL_LABELS[config.campusVpn.protocol]), port: config.campusVpn.socksPort })
                : t("merge.reuse", { port: config.campusVpn.socksPort })
              : t("common.notConfigured"),
            to: ROUTES.setupCampus,
          },
          {
            title: t("dashboard.sshCard"),
            icon: TerminalSquare,
            ok: sshConfigured,
            detail: sshConfigured ? `${config.sshProxy.host}:${config.sshProxy.port}` : t("common.disabled"),
            to: ROUTES.setupSsh,
          },
        ].map((item) => (
          <Link key={item.title} to={item.to}>
            <Card interactive className="flex flex-col gap-2.5 p-4">
              <div className="flex items-center flex-wrap justify-between gap-2">
                <div className="flex min-w-0 items-center gap-2.5">
                  <div
                    className={cn(
                      "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border",
                      item.ok
                        ? "border-[var(--ok)]/25 bg-[var(--ok)]/10 text-[var(--ok)]"
                        : "border-line bg-card text-ink-muted",
                    )}
                  >
                    <item.icon size={15} />
                  </div>
                  <span className="truncate text-[13px] font-medium text-ink">{item.title}</span>
                </div>
                <Badge tone={item.ok ? "ok" : "muted"} className="shrink-0 whitespace-nowrap">
                  {item.ok ? t("common.configured") : t("common.notConfigured")}
                </Badge>
              </div>
              <div className="truncate text-[13px] text-ink-muted">{item.detail}</div>
            </Card>
          </Link>
        ))}
      </div>

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <RuleSettings />
          <RuleImportPanel
            profile={importedRules}
            savedProfile={savedProfile}
            onChange={setImportDraft}
            onApply={saveAndApplyRules}
            onSave={async () => {
              const ok = await patchConfig((c) => ({ ...c, routing: { ...c.routing, importedRules } }), { silent: false });
              if (ok) setImportDraft(undefined);
            }}
            running={Boolean(engine?.running)}
            disabled={Boolean(busy)}
          />
        </div>
        <RuleSummary />
      </div>
      <div className="mt-5 space-y-5">
        <ProxyGroups />
        <DiagnosticsPanel />
        <LiveHits />
        <Button variant="ghost" onClick={() => navigate(ROUTES.setupSsh)}>{t("nav.setupSsh")}</Button>
      </div>
    </>
  );
}
