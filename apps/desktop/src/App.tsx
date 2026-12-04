import { useEffect, useRef } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";

import { AppShell } from "@/components/layout/AppShell";
import { VpnAuthDialog } from "@/components/features/VpnAuthDialog";
import { Logo } from "@/components/layout/Logo";
import { Spinner } from "@/components/ui";
import { EVENTS, ROUTES } from "@/lib/constants";
import { onEvent } from "@/lib/ipc";
import { isSetupComplete } from "@/lib/setup";
import { Analytics } from "@/pages/Analytics";
import { Dashboard } from "@/pages/Dashboard";
import { Logs } from "@/pages/Logs";
import { Merge } from "@/pages/Merge";
import { Settings } from "@/pages/Settings";
import { SetupCampusVpn } from "@/pages/SetupCampusVpn";
import { SetupSsh } from "@/pages/SetupSsh";
import { SetupSubscription } from "@/pages/SetupSubscription";
import { useAppStore } from "@/stores/app";

function SplashScreen() {
  const t = useAppStore((state) => state.t);
  return (
    <div className="flex h-full w-full flex-col items-center justify-center gap-4">
      <Logo size={76} />
      <div className="text-[15px] font-semibold tracking-tight text-ink">LabVPN</div>
      <Spinner size={18} />
      <div className="text-[11.5px] text-ink-muted">{t("common.splashLoading")}</div>
    </div>
  );
}

export function App() {
  const init = useAppStore((state) => state.init);
  const ready = useAppStore((state) => state.ready);
  const loading = useAppStore((state) => state.loading);
  const config = useAppStore((state) => state.config);
  const navigate = useNavigate();
  const location = useLocation();
  const initialRedirected = useRef(false);

  useEffect(() => {
    void init();
  }, [init]);

  useEffect(() => onEvent(EVENTS.navigateSettings, () => navigate(ROUTES.settings)), [navigate]);

  useEffect(() => {
    if (!ready || !config || initialRedirected.current) return;
    initialRedirected.current = true;
    if (!isSetupComplete(config) && location.pathname === ROUTES.dashboard) {
      navigate(ROUTES.setupSubscription, { replace: true });
    }
  }, [ready, config, location.pathname, navigate]);

  return (
    <>
      <VpnAuthDialog />
      {loading || !ready ? (
        <SplashScreen />
      ) : (
        <AppShell>
          <Routes>
            <Route path={ROUTES.dashboard} element={<Dashboard />} />
            <Route path={ROUTES.analytics} element={<Analytics />} />
            <Route path={ROUTES.setupSubscription} element={<SetupSubscription />} />
            <Route path={ROUTES.setupCampus} element={<SetupCampusVpn />} />
            <Route path={ROUTES.setupSsh} element={<SetupSsh />} />
            <Route path={ROUTES.merge} element={<Merge />} />
            <Route path={ROUTES.logs} element={<Logs />} />
            <Route path={ROUTES.settings} element={<Settings />} />
            <Route path="*" element={<Navigate to={ROUTES.dashboard} replace />} />
          </Routes>
        </AppShell>
      )}
    </>
  );
}
