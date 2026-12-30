import { TechnicalDetails } from "./TechnicalDetails";
import { GraduationCap } from "lucide-react";
import { Link } from "react-router-dom";
import { Badge, Card, CardHeader, Row, StatusDot } from "@/components/ui";
import { PROTOCOL_LABELS } from "@/lib/campus";
import { ROUTES } from "@/lib/constants";
import { useAppStore } from "@/stores/app";
export function VpnStatusCard({ compact = false }: { compact?: boolean }) {
  const t = useAppStore((state) => state.t);
  const vpn = useAppStore((state) => state.vpn);
  const tongji = useAppStore((state) => state.tongji);
  const campus = useAppStore((state) => state.campus);
  const config = useAppStore((state) => state.config);

  const tone =
    vpn?.state === "running" || vpn?.state === "reusing"
      ? "ok"
      : vpn?.state === "error"
        ? "err"
        : vpn?.state === "starting"
          ? "warn"
          : "muted";

  const labels = {
    running: t("status.vpnRunning"),
    reusing: t("status.vpnReusing"),
    starting: t("status.connecting"),
    stopped: t("status.vpnStopped"),
    disabled: t("status.vpnDisabled"),
    error: t("status.error"),
    detecting: t("status.idle"),
  };
  const dual = config?.tongjiVpn.enabled && config.campusVpn.enabled;
  const skipped = campus?.onCampus && config?.campusVpn.skipWhenOnCampus && vpn?.state === "stopped";
  const stateLabel = skipped ? t("dual.onCampus") : labels[vpn?.state ?? "stopped"];

  const protocolSubtitle =
    !config && !vpn
      ? t("logs.fdu")
      : vpn && !vpn.managed
        ? t("setupCampus.reuse")
        : `${t(PROTOCOL_LABELS[config?.campusVpn.protocol ?? "easyconnect"])} · ${t("logs.fdu")}`;

  return (
    <Card>
      <CardHeader
        title={t(dual ? "dual.both" : "dashboard.vpnCard")}
        subtitle={protocolSubtitle}
        icon={<GraduationCap size={15} />}
        actions={
          <Badge tone={tone}>
            {dual ? t("setupCampus.schoolFudan") : null}
            <StatusDot tone={tone} pulse={vpn?.state === "running" || vpn?.state === "starting"} />
            {stateLabel}
          </Badge>
        }
      />
      <Row label={t("vpnCard.mode")} value={vpn?.managed ? t("vpnCard.modeManaged") : t("vpnCard.modeReuse")} />
      <Row label={t("logs.socks")} value={vpn ? `127.0.0.1:${vpn.socksPort}` : "—"} mono />
      {dual ? (
        <div className="mt-2 border-t border-line pt-2">
          <Row label={t("setupCampus.schoolTongji")} value={labels[tongji?.state ?? "stopped"]} />
          <Row label={config.tongjiVpn.managed ? t("logs.motion") : t("logs.socks5")}
            value={`127.0.0.1:${tongji?.socksPort ?? config.tongjiVpn.socksPort}`} mono />
          <TechnicalDetails raw={tongji?.lastError} />
        </div>
      ) : null}
      {!compact ? <Row label={t("vpnCard.binary")} value={vpn?.binaryPath ?? t("vpnCard.binaryMissing")} mono /> : null}
      <TechnicalDetails raw={vpn?.lastError || vpn?.message} />
      <div className="mt-3 flex items-center justify-between">
        <Link to={ROUTES.setupCampus} className="text-[13px] text-brand hover:underline">
          {t("nav.setupCampus")} →
        </Link>
      </div>
    </Card>
  );
}
