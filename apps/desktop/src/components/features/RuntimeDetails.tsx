import { useNavigate } from "react-router-dom";
import { Button, Card, CardHeader, Row } from "@/components/ui";
import { ROUTES } from "@/lib/constants";
import { useAppStore } from "@/stores/app";
import { CampusCard } from "./CampusCard";
import { EnvironmentPanel } from "./EnvironmentPanel";
import { SshCard } from "./SshCard";
import { TechnicalDetails } from "./TechnicalDetails";
import { VpnStatusCard } from "./VpnStatusCard";

export function RuntimeDetails() {
  const { engine, system, busy, refresh, restart, t } = useAppStore();
  const navigate = useNavigate();
  const warnings = new Set([engine?.lastError, ...engine?.warnings ?? [], ...system?.proxyWarnings ?? [],
    ...system?.portConflicts ?? []].filter(Boolean));
  return (
    <section className="mt-5 space-y-5">
      <Card>
        <CardHeader title={t("logs.runtime")} actions={<>
          <Button size="sm" disabled={!!busy} onClick={() => void refresh()}>{t("logs.refresh")}</Button>
          <Button size="sm" disabled={!engine?.running || !!busy}
            onClick={() => { navigate(ROUTES.dashboard); void restart(); }}>{t("common.restart")}</Button>
        </>} />
        <div className="grid grid-cols-2 gap-x-8">
          <Row label={t("logs.mode")} value={!engine?.running ? t("status.disconnected")
            : t(engine.mode === "tun" ? "logs.tun" : "logs.system")} />
          <Row label={t("logs.pid")} value={String(engine?.pid ?? "—")} mono />
          <Row label={t("logs.local")} value={engine ? `127.0.0.1:${engine.mixedPort}` : "—"} mono />
          <Row label={t("settings.controllerPort")} value={String(engine?.controllerPort ?? "—")} mono />
        </div>
        <TechnicalDetails raw={[...warnings].join("\n")} />
      </Card>
      <EnvironmentPanel />
      <div className="grid grid-cols-2 items-start gap-4">
        <CampusCard />
        <VpnStatusCard />
        <SshCard />
      </div>
    </section>
  );
}
