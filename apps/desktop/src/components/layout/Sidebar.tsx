import {
  GraduationCap,
  ArrowDownToLine,
  BarChart3,
  LayoutDashboard,
  Monitor,
  Moon,
  Route,
  ScrollText,
  Settings,
  Sun,
  TerminalSquare,
  CloudDownload,
  ShieldCheck,
} from "lucide-react";
import { NavLink, useLocation } from "react-router-dom";

import { Logo } from "@/components/layout/Logo";
import { StatusDot } from "@/components/ui";
import { APP_VERSION, ROUTES } from "@/lib/constants";
import { cn } from "@/lib/cn";
import { isSetupComplete } from "@/lib/setup";
import { useAppStore } from "@/stores/app";

const wizardItems = [
  { to: ROUTES.setupSubscription, labelKey: "nav.setupSubscription" as const, icon: CloudDownload },
  { to: ROUTES.setupCampus, labelKey: "nav.setupCampus" as const, icon: GraduationCap },
  { to: ROUTES.setupSsh, labelKey: "nav.setupSsh" as const, icon: TerminalSquare },
];

export function Sidebar() {
  const t = useAppStore((state) => state.t);
  const engine = useAppStore((state) => state.engine);
  const config = useAppStore((state) => state.config);
  const system = useAppStore((state) => state.system);
  const update = useAppStore((state) => state.update);
  const openUpdateDialog = useAppStore((state) => state.openUpdateDialog);
  const themeMode = useAppStore((state) => state.themeMode);
  const watermelon = useAppStore((state) => state.themePreset === "watermelon");
  const setThemeMode = useAppStore((state) => state.setThemeMode);
  const location = useLocation();
  const ready = isSetupComplete(config);
  const skippedVersion = config?.update?.skippedVersion ?? null;
  const hasUpdate = Boolean(
    update?.hasUpdate && update.latest !== skippedVersion,
  );
  const nextThemeMode = themeMode === "system" ? "light" : themeMode === "light" ? "dark" : "system";
  const ThemeIcon = themeMode === "system" ? Monitor : themeMode === "light" ? Sun : Moon;
  const themeLabel =
    themeMode === "system"
      ? t("settings.themeSystem")
      : themeMode === "light"
        ? t("settings.themeLight")
        : t("settings.themeDark");

  const NavItem = ({
    to,
    label,
    icon: Icon,
    badge,
  }: {
    to: string;
    label: string;
    icon: typeof LayoutDashboard;
    badge?: string;
  }) => (
    <NavLink
      to={to}
      className={({ isActive }) => cn("nav-item", (isActive || (to !== "/" && location.pathname.startsWith(to))) && "active")}
    >
      <Icon size={16} strokeWidth={1.9} />
      <span className="flex-1 truncate">{label}</span>
      {badge ? <span className="chip !px-1.5 !py-0 text-[10px]">{badge}</span> : null}
    </NavLink>
  );

  return (
    <aside className="flex h-full w-[232px] shrink-0 flex-col border-r border-line bg-[var(--sidebar-bg)] px-3 py-4">
      <div className="mb-5 flex items-center gap-2.5 px-2">
        <Logo size={40} />
        <div className="min-w-0">
          <div className="text-[15px] font-semibold tracking-tight text-ink">LabVPN</div>
          <div className="truncate text-[10.5px] text-ink-muted">
            {watermelon ? t("themePreset.watermelon") : t("common.tagline")}
          </div>
        </div>
      </div>

      <nav className="flex flex-1 flex-col gap-0.5 overflow-y-auto">
        <NavItem to={ROUTES.dashboard} label={t("nav.dashboard")} icon={LayoutDashboard} />
        <NavItem to={ROUTES.analytics} label={t("nav.analytics")} icon={BarChart3} />
        <div className="mt-3 mb-1 px-2 text-[10px] font-semibold uppercase tracking-[0.16em] text-ink-muted">
          {t("configTabs.parallel")}
          {!ready ? (
            <span className="ml-1.5 rounded bg-[var(--warn)]/15 px-1 py-0.5 text-[9px] normal-case text-[var(--warn)]">
              {t("nav.firstRun")}
            </span>
          ) : null}
        </div>
        {wizardItems.map((item) => (
          <NavItem key={item.to} to={item.to} label={t(item.labelKey)} icon={item.icon} />
        ))}
        <div className="mt-3 mb-1 px-2 text-[10px] font-semibold uppercase tracking-[0.16em] text-ink-muted">
          {t("nav.tools")}
        </div>
        <NavItem to={ROUTES.merge} label={t("nav.merge")} icon={Route} />
        <NavItem to={ROUTES.logs} label={t("nav.logs")} icon={ScrollText} />
        <NavItem to={ROUTES.settings} label={t("nav.settings")} icon={Settings} />
      </nav>

      <div className="mt-3 space-y-2 rounded-xl border border-line bg-[var(--bg-elev)]/60 p-3">
        <div className="flex items-center gap-2">
          <StatusDot tone={engine?.running ? "ok" : "muted"} pulse={engine?.running ?? false} />
          <span className="text-[11.5px] font-medium text-ink-soft">
            {engine?.running ? t("status.connected") : t("status.disconnected")}
          </span>
          <ShieldCheck size={13} className={engine?.running ? "ml-auto text-[var(--ok)]" : "ml-auto text-ink-muted"} />
        </div>
        <div className="flex items-center justify-between gap-2 text-[10.5px] text-ink-muted">
          <span className="truncate">
            {engine?.mode === "tun" ? t("mode.tun") : engine?.running ? t("mode.systemProxy") : t("status.idle")}
          </span>
          <span className="flex shrink-0 items-center gap-1.5">
            {hasUpdate && update ? (
              <button
                type="button"
                onClick={openUpdateDialog}
                title={t("update.tip")}
                className="flex items-center gap-0.5 rounded-full bg-[var(--brand-soft)] px-1.5 py-0.5 text-[9.5px] font-medium text-brand transition hover:brightness-110"
              >
                <ArrowDownToLine size={9} />
                {update.latest}
              </button>
            ) : null}
            <span className="font-mono tabular-nums">v{system?.appVersion ?? APP_VERSION}</span>
          </span>
        </div>
        <button
          type="button"
          onClick={() => setThemeMode(nextThemeMode)}
          title={`${t("sidebar.themeLabel")}：${themeLabel}`}
          className="flex w-full items-center justify-between rounded-lg border border-line bg-card px-2.5 py-1.5 text-[11px] text-ink-soft transition hover:border-line-strong hover:text-ink"
        >
          <span className="flex items-center gap-1.5">
            <ThemeIcon size={12} className="text-brand" />
            <span>{t("sidebar.themeLabel")}</span>
          </span>
          <span className="text-ink-muted">{themeLabel}</span>
        </button>
      </div>
    </aside>
  );
}
