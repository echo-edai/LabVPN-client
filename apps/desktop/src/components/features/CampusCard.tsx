import { RefreshCw, Wifi, WifiOff } from "lucide-react";
import { Link } from "react-router-dom";
import { Puppy } from "./Watermelon";
import { Button, Card, CardHeader, StatusDot } from "@/components/ui";
import { pingTargetOf, schoolOf } from "@/lib/campus";
import { ROUTES } from "@/lib/constants";
import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/app";

export function CampusCard({ compact = false }: { compact?: boolean }) {
  const t = useAppStore((state) => state.t);
  const watermelon = useAppStore((state) => state.themePreset === "watermelon");
  const campus = useAppStore((state) => state.campus);
  const config = useAppStore((state) => state.config);
  const refreshCampus = useAppStore((state) => state.refreshCampus);
  const setCampusOverride = useAppStore((state) => state.setCampusOverride);
  const system = useAppStore((state) => state.system);

  const onCampus = campus?.onCampus ?? false;
  const override = campus?.manualOverride ?? system?.campusOverride ?? null;
  const pingHost = config
    ? pingTargetOf(schoolOf(config.campusVpn.server), config.campusVpn.probeTargets)?.host
    : undefined;
  const pingSignal = campus?.signals.find((signal) => signal.kind === "pingProbe");
  const matchedSignals = (campus?.signals ?? []).filter((signal) => signal.ok);
  const missed = pingHost
    ? t("campusCard.pingUnreachable", { host: pingHost })
    : t(campus?.signals.length ? "campusCard.noMatchedSignals" : "campusCard.noTargets");
  const basis =
    pingSignal?.ok && pingHost
      ? t("campusCard.pingReachable", { host: pingHost })
      : matchedSignals.length > 0
        ? matchedSignals
            .slice(0, 2)
            .map((signal) => `${signal.name}`)
            .join(" · ")
        : missed;

  return (
    <Card>
      <CardHeader
        title={t("dashboard.campusCard")}
        subtitle={system?.wifiSsid ?? system?.defaultInterface ?? "—"}
        icon={<Wifi size={15} />}
        actions={
          <Button
            size="sm"
            variant="ghost"
            icon={<RefreshCw size={12} />}
            onClick={() => void refreshCampus()}
          >
            {t("setupCampus.refreshDetect")}
          </Button>
        }
      />
      <div className="flex items-start gap-2.5">
        {watermelon ? (
          <div className="puppy-paper flex h-12 w-[68px] shrink-0 items-center overflow-hidden rounded-xl">
            <Puppy pose="checking" className="w-full" />
          </div>
        ) : (
          <div
            className={cn(
              "mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border",
              onCampus
                ? "border-[var(--ok)]/25 bg-[var(--ok)]/10 text-[var(--ok)]"
                : "border-line bg-card text-ink-muted",
            )}
          >
            {onCampus ? <Wifi size={17} /> : <WifiOff size={17} />}
          </div>
        )}
        <div className="min-w-0 flex-1">
          <div className="text-[15px] font-semibold leading-5 text-ink">
            {onCampus ? t("status.onCampus") : t("status.offCampus")}
          </div>
          <div className="mt-0.5 break-words text-[13px] leading-4 text-ink-muted">
            {campus ? `${t("campusCard.basis")}：${basis}` : t("status.campusUnknown")}
          </div>
        </div>
      </div>
      <div className="mt-2.5 flex flex-wrap items-center gap-1">
        <span className="mr-0.5 text-[13px] text-ink-muted">{t("status.manual")}</span>
        {([
          { value: null, label: t("setupCampus.overrideAuto") },
          { value: true, label: t("setupCampus.overrideOn") },
          { value: false, label: t("setupCampus.overrideOff") },
        ] as const).map((item) => (
          <button
            key={String(item.value)} aria-pressed={override === item.value}
            type="button"
            onClick={() => void setCampusOverride(item.value)}
            className={cn(
              "rounded-lg px-2 py-1 text-[13px] transition",
              override === item.value
                ? "bg-[var(--brand-soft)] text-brand"
                : "text-ink-muted hover:bg-card hover:text-ink",
            )}
          >
            {item.label}
          </button>
        ))}
      </div>

      {campus ? (
        <>
          <div className="mt-3 flex items-start justify-between gap-2 rounded-lg border border-line bg-card px-2.5 py-2 text-[13px] leading-4 text-ink-muted">
            <span>{t(config?.tongjiVpn.enabled ? "dual.detection" : "campusCard.autoSwitch")}</span>
            <Link to={ROUTES.setupCampus + "#advanced"} className="shrink-0 text-brand hover:underline">
              {t("campusCard.editBasis")}
            </Link>
          </div>
          <div className="mt-2.5 max-h-48 space-y-1 overflow-y-auto scroll-slim pr-1">
            {[...campus.signals]
              .sort((a, b) => Number(b.ok) - Number(a.ok))
              .filter((signal) => (compact ? signal.ok : true))
              .slice(0, compact ? 4 : 10)
              .map((signal, index) => (
                <div key={`${signal.name}-${index}`} className="flex items-start gap-2 rounded-lg px-1 py-1">
                  <StatusDot tone={signal.ok ? "ok" : "muted"} />
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] leading-4 text-ink-soft">{signal.name}</div>
                    <div className="break-words text-[13px] leading-4 text-ink-muted">{signal.detail}</div>
                  </div>
                </div>
              ))}
            {compact && campus.signals.length > 0 && campus.signals.every((signal) => !signal.ok) ? (
              <div className="text-[13px] text-ink-muted">{t("campusCard.noMatchedSignals")}</div>
            ) : null}
          </div>
        </>
      ) : (
        <div className="mt-4 text-[13px] text-ink-muted">{t("dashboard.noCampusData")}</div>
      )}
    </Card>
  );
}
