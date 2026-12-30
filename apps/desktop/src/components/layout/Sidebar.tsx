import { ArrowDownToLine, BarChart3, ChevronDown, GraduationCap, House, Monitor, Moon,
  Route, ScrollText, Settings, SlidersHorizontal, Sun, TerminalSquare, Waypoints } from "lucide-react";
import { useState } from "react";
import { NavLink, useLocation } from "react-router-dom";
import { Logo } from "./Logo";
import { StatusDot } from "@/components/ui";
import { APP_VERSION, ROUTES } from "@/lib/constants";
import { useAppStore } from "@/stores/app";

const main = [
  ["dashboard", House], ["setupSubscription", Waypoints], ["setupCampus", GraduationCap], ["settings", Settings],
] as const;
const more = [
  ["analytics", BarChart3], ["merge", Route], ["setupSsh", TerminalSquare], ["logs", ScrollText],
] as const;
const storageKey = "labvpn.advanced";

export function Sidebar() {
  const { t, engine, busy, system, config, update, openUpdateDialog, themeMode, setThemeMode } = useAppStore();
  const { pathname } = useLocation();
  const [expanded, setExpanded] = useState(() => {
    try { return localStorage.getItem(storageKey) === "true" || more.some(([key]) => ROUTES[key] === pathname); }
    catch { return false; }
  });
  const ThemeIcon = themeMode === "system" ? Monitor : themeMode === "light" ? Sun : Moon;
  const themeLabel = t(themeMode === "system" ? "settings.themeSystem" : themeMode === "light" ? "settings.themeLight" : "settings.themeDark");
  const next = themeMode === "system" ? "light" : themeMode === "light" ? "dark" : "system";
  const status = busy === "disconnect" || engine?.state === "stopping" ? "status.disconnecting"
    : busy === "connect" || busy === "restart" || engine?.state === "starting" ? "status.connecting"
    : engine?.running ? "status.connected" : "status.disconnected";
  const item = ([key, Icon]: (typeof main)[number] | (typeof more)[number]) => (
    <NavLink key={key} to={ROUTES[key]} className={({ isActive }) => isActive ? "nav-item active" : "nav-item"}>
      <Icon size={19} strokeWidth={1.85} />{t(`nav.${key}`)}
    </NavLink>
  );
  return (
    <aside className="rail">
      <div className="flex items-center gap-2.5 px-2 pb-7 pt-1">
        <Logo size={42} /><strong className="text-xl tracking-tight">{t("common.appName")}</strong>
      </div>
      <nav className="scroll-slim flex flex-1 flex-col gap-1 p-1">
        {main.map(item)}
        <hr className="mx-2 my-3 border-line" />
        <button className="nav-item" aria-expanded={expanded} onClick={() => {
          setExpanded(!expanded);
          try { localStorage.setItem(storageKey, String(!expanded)); } catch { /* 无存储时只记本次 */ }
        }}>
          <SlidersHorizontal size={18} />{t("nav.tools")}
          <ChevronDown size={16} className={expanded ? "ml-auto rotate-180" : "ml-auto"} />
        </button>
        {expanded && more.map(item)}
      </nav>
      <div className="rail-status">
        <div className="flex items-center gap-2 font-medium">
          <StatusDot tone={engine?.running ? "ok" : "muted"} />{t(status)}
        </div>
        <div className="mt-1 flex items-center gap-1.5 text-[13px] text-ink-muted">
          v{system?.appVersion ?? APP_VERSION}
          {update?.hasUpdate && update.latest !== config?.update?.skippedVersion &&
            <button onClick={openUpdateDialog} aria-label={t("update.tip")} className="flex items-center gap-1 text-brand">
              <ArrowDownToLine size={14} />{update.latest}
            </button>}
        </div>
        <button className="mt-3 flex w-full items-center gap-2 border-t border-line pt-3 text-[13px] text-ink-soft"
          onClick={() => setThemeMode(next)}>
          <ThemeIcon size={16} />{t("sidebar.themeLabel")}<span className="ml-auto">{themeLabel}</span>
        </button>
      </div>
    </aside>
  );
}
