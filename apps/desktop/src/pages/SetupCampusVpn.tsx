import { Check, CircleAlert, CircleCheck, CircleMinus } from "lucide-react";
import { useEffect, useState } from "react";
import { ROUTES } from "@/lib/constants";
import { useLocation, useNavigate } from "react-router-dom";
import { CampusAdvancedCard } from "@/components/features/CampusAdvancedCard";
import { CampusCard } from "@/components/features/CampusCard";
import { CampusServer } from "@/components/features/CampusServer";
import { SchoolPicker } from "@/components/features/SchoolPicker";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { PageHeader } from "@/components/layout/PageHeader";
import { Button, Card, Switch } from "@/components/ui";
import { campusRows } from "@/lib/access";
import { schoolOf } from "@/lib/campus";
import { translateFailure } from "@/lib/problems";
import type { VpnTestResult } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { useCampusDraft } from "@/stores/useCampusDraft";
import { useRecovery } from "@/stores/useRecovery";

export function SetupCampusVpn() {
  const { t, config, busy, saving, testVpn, vpn, tongji, campus, engine, clearVpnSession, requestConnection } = useAppStore();
  const navigate = useNavigate();
  const form = useCampusDraft();
  const { draft, dirty, save, edit } = form;
  const { primary, second } = draft;
  const recover = useRecovery();
  const { hash, key } = useLocation();
  const [result, setResult] = useState<{ test: VpnTestResult; second: boolean } | null>(null);
  const [testing, setTesting] = useState<number | null>(null);
  const disabled = Boolean(busy || saving || testing !== null);
  const dual = second.enabled && primary.enabled;
  const rows = campusRows(config!, vpn, tongji, campus, Boolean(engine?.running));
  const focus = (id: string) => (document.getElementById(id) ?? document.getElementById("login"))?.focus();

  useEffect(() => {
    if (hash) focus(hash.slice(1));
  }, [hash, key]);
  useEffect(() => { if (dirty) setResult(null); }, [dirty]);

  const test = async (index: number) => {
    setTesting(index);
    setResult(null);
    if (!dirty || await save()) {
      const checked = await testVpn(index === 1);
      if (checked) setResult({ test: checked, second: index === 1 });
    }
    setTesting(null);
  };
  const retryLogin = async () => {
    if (await clearVpnSession()) { navigate(ROUTES.dashboard); requestConnection(); }
  };
  const failedTest = result && !result.test.ok && translateFailure({
    raw: result.test.message, campus: true, second: result.second,
    managed: result.second ? second.managed : primary.managed,
  });

  return (
    <>
      <PageHeader title={t("nav.setupCampus")} actions={<>
        <span role="status" className="muted">{dirty ? t("campus.unsaved") : t("campus.saved")}</span>
        <Button variant="primary" disabled={disabled || !dirty} loading={saving} icon={<Check size={16} />}
          onClick={() => void save()}>{t("common.save")}</Button>
      </>} />
      <Card className="space-y-5">
        <h2>{t("setup.school")}</h2>
        <fieldset disabled={disabled}><SchoolPicker form={form} /></fieldset>
        {primary.enabled && <>
          <Switch checked={primary.skipWhenOnCampus} disabled={disabled} label={t("setupCampus.skipWhenOnCampus")}
            description={dual ? t("campus.fudanSkip") : schoolOf(primary.server) === "tongji" ? t("campus.tongjiSkip") : undefined}
            onChange={(value) => edit({ skipWhenOnCampus: value, autoDetectCampus: value || primary.autoDetectCampus })} />
          {dual && ["global", "direct"].includes(config!.routing.preset) && <p className="text-warn">{t("campus.incompatible")}</p>}
          <div className="divide-y divide-line border-t border-line">
            {[primary, ...(dual ? [second] : [])].map((school, index) => {
              const row = rows[index];
              const tested = result && result.second === Boolean(index) ? result.test : null;
              const failure = !dirty && row?.failure;
              const problem = tested ? failedTest || null : failure ? translateFailure(failure) : null;
              const browser = !index && primary.managed && primary.protocol === "atrust";
              const Icon = problem ? CircleAlert : tested || (!dirty && row?.good) ? CircleCheck : CircleMinus;
              return (
                <div className="flex flex-wrap items-center gap-3 pt-4 pb-2" key={index}>
                  <Icon size={19} className={problem ? "text-warn" : "text-ink-soft"} />
                  <div className="min-w-0 flex-1" aria-live="polite">
                    {dual && <strong>{t(index ? "setupCampus.schoolTongji" : "setupCampus.schoolFudan")} · </strong>}
                    {problem ? t(problem.title) : tested ? t(school.managed ? "campus.passed" : "campus.reused")
                      : dirty || !row ? t("campus.testHint") : t(row.text)}
                    {problem && <p className="muted">{t(browser && problem.action === "account" ? "issue.signInWindow" : problem.body)}</p>}
                    <TechnicalDetails raw={tested ? [tested.message, ...(tested.logLines ?? [])].join("\n") : problem?.raw} />
                  </div>
                  {problem && (problem.action !== "account" || browser) &&
                    <Button size="sm" disabled={disabled} onClick={() => browser && problem.action === "account"
                      ? void retryLogin() : recover(tested ? { raw: tested.message, campus: true, managed: school.managed, second: Boolean(index) } : failure || null)}>
                      {t(browser && problem.action === "account" ? "campus.signIn" : "common.fix")}
                    </Button>}
                  <Button id={index ? "login2" : "login"} disabled={disabled} loading={testing === index} onClick={() => void test(index)}>
                    {t(!dual ? "setupCampus.test" : index ? "campus.testTongji" : "campus.testFudan")}
                  </Button>
                </div>
              );
            })}
          </div>
        </>}
        {form.invalid && !primary.server.trim() && <p role="alert" className="text-err">{t("campus.serverHint")}</p>}
      </Card>
      <details className="fold" open={hash === "#advanced" || undefined}>
        <summary id="advanced">{t("common.advanced")}</summary>
        <fieldset disabled={disabled} className="space-y-5">
          <CampusServer form={form} />
          <CampusAdvancedCard form={form} />
          <Button disabled={!dirty} onClick={() => void save()}>{t("common.save")}</Button>
        </fieldset>
        <CampusCard />
      </details>
    </>
  );
}
