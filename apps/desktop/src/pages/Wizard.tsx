import { ArrowLeft, ArrowRight, Check, CircleCheck, Power } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { SchoolPicker } from "@/components/features/SchoolPicker";
import { SubscriptionInput } from "@/components/features/SubscriptionInput";
import { Puppy } from "@/components/features/Watermelon";
import { Logo } from "@/components/layout/Logo";
import { Button } from "@/components/ui";
import { hasAccess, hasSubscription } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import { displayName } from "@/lib/nodes";
import { choiceOf } from "@/lib/schools";
import { useAppStore } from "@/stores/app";
import { useCampusDraft } from "@/stores/useCampusDraft";
import { useNodes } from "@/stores/nodes";

export default function Wizard() {
  const { t, config, busy, saving, requestConnection, engine, language, setLanguage } = useAppStore();
  const form = useCampusDraft();
  const navigate = useNavigate();
  const [step, setStep] = useState(1);
  const [returning] = useState(Boolean(config!.ui.setupCompleted || engine?.running));
  const [found, setFound] = useState<number | null>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const count = useNodes((s) => s.data.nodes.length);
  const disabled = Boolean(busy || saving);
  const sub = hasSubscription(config!);
  const ready = hasAccess(config!);
  const school = choiceOf(config!);
  const name = t(school === "both" ? "setup.bothNames" : school === "tongji" ? "setupCampus.schoolTongji"
    : school === "fudan" ? "setupCampus.schoolFudan" : "nav.setupCampus");
  const exit = () => navigate(ROUTES.dashboard, { replace: true });
  const [keepSchool] = useState(Boolean(config!.ui.setupCompleted && config!.campusVpn.enabled));
  const save = async (skip: boolean) => {
    if ((skip && keepSchool) || await form.save(skip)) setStep(2);
  };
  const finish = () => {
    exit();
    if (ready) requestConnection();
  };

  useEffect(() => { title.current?.focus(); }, [step, found]);
  const titleKey = step === 1 ? "setup.school" : step === 2 ? "setup.paste" : ready ? "setup.finish" : "setup.empty";
  const items = [
    sub && t("setup.overseas"), school !== "none" && t("setup.campus", { school: name }),
    config!.sshProxy.enabled && t("setup.ssh"),
  ].filter(Boolean);
  return (
    <main className="wizard scroll-slim">
      <header className="flex items-center gap-3">
        <Logo size={38} /><strong className="text-lg">{t("common.appName")}</strong>
        <Button className="ml-auto" variant="ghost" disabled={disabled} onClick={() => setLanguage(language === "zh-CN" ? "en-US" : "zh-CN")}>
          {t(language === "zh-CN" ? "common.en" : "common.zh")}
        </Button>
      </header>
      <section className="wizard-sheet">
        <div className="flex items-center gap-4 text-[13px] font-medium text-ink-soft">
          {t("setup.progress", { step })}
          <div className="flex gap-1.5" aria-hidden="true">{[1, 2, 3].map((n) =>
            <span key={n} className={n <= step ? "step done" : "step"} />)}</div>
        </div>
        <div className="wizard-question">
          <h1 tabIndex={-1} ref={title}>{t(titleKey)}</h1>
          <div className="puppy-paper"><Puppy pose={step === 1 ? "idle" : step === 2 ? "listening" : "online"} /></div>
        </div>
        {step === 1 ? <fieldset disabled={disabled}><SchoolPicker form={form} /></fieldset>
          : step === 2 ? <>
            {found === null ? <SubscriptionInput wizard onImported={setFound} /> :
              <div className="flex items-center gap-3">
                <CircleCheck className="text-ok" /><strong role="status">{t("setup.found", { count: count || found })}</strong>
                <Button variant="ghost" onClick={() => setFound(null)}>{t("setup.other")}</Button>
              </div>}
            {sub && found === null && <p className="muted mt-4">{t("sub.current", {
              name: displayName(config!.subscription.name, t("sub.title")),
            })}</p>}
          </> : ready ? <ul className="space-y-3">{items.map((item) =>
            <li className="flex items-center gap-3 text-[16px]" key={String(item)}><Check className="text-ok" size={20} />{item}</li>)}</ul>
          : <p>{t("setup.emptyHelp")}</p>}
        <footer className="flex flex-wrap items-center gap-3">
          <Button variant="ghost" disabled={disabled} icon={<ArrowLeft size={16} />}
            onClick={() => step === 1 ? exit() : setStep(step - 1)}>
            {t(step > 1 ? "common.back" : returning ? "setup.exit" : "setup.toHome")}
          </Button>
          <div className="flex-1" />
          {step === 1 ? <>
            <Button variant="ghost" disabled={disabled} onClick={() => void save(true)}>{t(keepSchool ? "setup.keepSchool" : "setup.skipSchool")}</Button>
            <Button variant="primary" disabled={disabled} loading={saving} onClick={() => void save(false)}>
              {t("common.next")}<ArrowRight size={17} />
            </Button>
          </> : step === 2 ?
            <Button disabled={disabled} variant={found !== null ? "primary" : "secondary"} onClick={() => setStep(3)}>
              {t(found !== null ? "common.next" : sub ? "setup.keepSub" : "setup.skipSub")}
            </Button>
          : <>
            {ready && <Button variant="ghost" disabled={disabled} onClick={exit}>{t("setup.later")}</Button>}
            <Button variant="primary" disabled={disabled} icon={ready && <Power size={18} />} onClick={finish}>
              {t(!ready ? "setup.done" : engine?.running ? "common.applyNow" : "setup.connect")}
            </Button>
          </>}
        </footer>
      </section>
    </main>
  );
}
