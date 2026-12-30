import { lazy, Suspense, useEffect, useRef } from "react";
import { Navigate, Outlet, useLocation, useMatch, useNavigate, type RouteObject } from "react-router-dom";
import { PageBoundary } from "@/components/layout/PageBoundary";
import { VpnAuthDialog } from "@/components/features/VpnAuthDialog";
import { ServicePrompt } from "@/components/features/ServicePrompt";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { Logo } from "@/components/layout/Logo";
import { Button, Spinner, ToastHost } from "@/components/ui";
import { EVENTS, ROUTES } from "@/lib/constants";
import { onEvent, previewTesting } from "@/lib/ipc";
import { isSetupComplete } from "@/lib/setup";
import { useAppStore } from "@/stores/app";
import { listenForNodes, useNodes } from "@/stores/nodes";

const pages = {
  dashboard: lazy(() => import("./pages/Dashboard").then((m) => ({ default: m.Dashboard }))),
  setupSubscription: lazy(() => import("./pages/SetupSubscription").then((m) => ({ default: m.SetupSubscription }))),
  setupCampus: lazy(() => import("./pages/SetupCampusVpn").then((m) => ({ default: m.SetupCampusVpn }))),
  settings: lazy(() => import("./pages/Settings").then((m) => ({ default: m.Settings }))),
  analytics: lazy(() => import("./pages/Analytics").then((m) => ({ default: m.Analytics }))),
  setupSsh: lazy(() => import("./pages/SetupSsh").then((m) => ({ default: m.SetupSsh }))),
  merge: lazy(() => import("./pages/Merge").then((m) => ({ default: m.Merge }))),
  logs: lazy(() => import("./pages/Logs").then((m) => ({ default: m.Logs }))),
};
const Wizard = lazy(() => import("./pages/Wizard"));
const AppShell = lazy(() => import("./components/layout/AppShell").then((m) => ({ default: m.AppShell })));

export function App() {
  const init = useAppStore((s) => s.init);
  const config = useAppStore((s) => s.config);
  const ready = useAppStore((s) => s.ready && !s.loading);
  const engine = useAppStore((s) => s.engine);
  const t = useAppStore((s) => s.t);
  const language = useAppStore((s) => s.language);
  const initError = useAppStore((s) => s.initError);
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const wizard = useMatch(ROUTES.wizard);
  const first = useRef(true);
  const sub = config?.subscription;

  useEffect(() => {
    const stop = listenForNodes();
    void init();
    return stop;
  }, [init]);
  useEffect(() => onEvent(EVENTS.navigateSettings, () => navigate(ROUTES.settings)), [navigate]);
  useEffect(() => { document.documentElement.lang = language; }, [language]);
  useEffect(() => {
    if (!config || !ready || !first.current) return;
    first.current = false;
    if (previewTesting && pathname === ROUTES.dashboard) {
      navigate(ROUTES.setupSubscription, { replace: true });
    } else if (!engine?.running && !isSetupComplete(config) && pathname === ROUTES.dashboard) {
      navigate(ROUTES.wizard, { replace: true });
    }
  }, [config, ready, pathname, navigate, engine?.running]);

  useEffect(() => {
    const current = useAppStore.getState().config;
    if (current && ready) void useNodes.getState().sync(current, Boolean(engine?.running && sub?.enabled));
  }, [ready, sub?.activeId, sub?.url, sub?.lastUpdated, sub?.enabled, engine?.running, engine?.startedAt]);

  const splash = <div role="status" className="grid h-full place-content-center justify-items-center gap-4">
    <Logo size={72} />
    {initError ? <>
      <h1 className="text-xl font-semibold">{t("toast.initFailed")}</h1>
      <p>{t("issue.initHint")}</p><Button variant="primary" onClick={() => void init()}>{t("common.again")}</Button>
      <TechnicalDetails raw={initError} />
    </> : <><Spinner size={20} />{t("common.splashLoading")}</>}
  </div>;
  return (
    <>
      <VpnAuthDialog />
      <ServicePrompt />
      <ToastHost />
      {!ready || !config ? splash : <Suspense fallback={splash}>
        {wizard ? <Outlet /> : <AppShell><Suspense fallback={splash}><Outlet /></Suspense></AppShell>}
      </Suspense>}
    </>
  );
}

// 由路由处理单页加载或渲染失败，保留其余页面和导航。
export const appRoutes: RouteObject[] = [{
  element: <App />, errorElement: <PageBoundary />,
  children: [
    { path: ROUTES.wizard, element: <Wizard />, errorElement: <PageBoundary /> },
    ...Object.entries(pages).map(([key, Page]) => ({
      path: ROUTES[key as keyof typeof pages], element: <Page />, errorElement: <PageBoundary />,
    })),
    { path: "*", element: <Navigate to={ROUTES.dashboard} replace /> },
  ],
}];
