import { CampusForward } from "./CampusForward";
import { Button, Field, Select, Switch, TextInput } from "@/components/ui";
import { appliesTo, schoolOf } from "@/lib/campus";
import { cn } from "@/lib/cn";
import type { ProbeTarget } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import type { CampusForm } from "@/stores/useCampusDraft";

export function CampusAdvancedCard({ form }: { form: CampusForm }) {
  const t = useAppStore((s) => s.t);
  const { primary, extraDomains, campusCidrs } = form.draft;
  const draft = { ...primary, extraDomains, campusCidrs };
  const protocol = primary.protocol;
  const school = schoolOf(primary.server);
  const onPatch = (changes: Partial<typeof draft>) => {
    const { extraDomains, campusCidrs, ...rest } = changes;
    form.patch({ primary: { ...primary, ...rest },
      extraDomains: extraDomains ?? draft.extraDomains, campusCidrs: campusCidrs ?? draft.campusCidrs });
  };
  const extraDomainsHint = (
    {
      easyconnect: "setupCampus.extraDomainsHint",
      atrust: "setupCampus.atrustDomainsHint",
      motionpro: "setupCampus.motionproDomainsHint",
    } as const
  )[draft.managed ? protocol : "easyconnect"];

  const updateTarget = (index: number, patch: Partial<ProbeTarget>) => {
    const nextTargets = draft.probeTargets.map((target, targetIndex) =>
      targetIndex === index ? { ...target, ...patch } : target,
    );
    onPatch({ probeTargets: nextTargets });
  };

  return (
    <div className="space-y-4">
      <Field
        label={t("setupCampus.extraDomains")}
        hint={t(extraDomainsHint)}
      >
        <TextInput
          value={draft.extraDomains}
          onChange={(event) => onPatch({ extraDomains: event.target.value })}
          placeholder={t("merge.domainsExample")}
          className="font-mono text-[13px]"
        />
      </Field>

      <CampusForward form={form} />
      <div className="space-y-2">
        {school === "tongji" ? <p className="hint">{t("setupCampus.fudanTargetsUnused")}</p> : null}
        {draft.probeTargets.map((target, index) => (
          <div
            key={index}
            className={cn(
              "grid grid-cols-[0.9fr_1.3fr_0.6fr_0.5fr_auto] items-center gap-2",
              !appliesTo(school, target) && "border-l-2 border-warn pl-2",
            )}
          >
            {!appliesTo(school, target) && <span className="hint col-span-full">{t("advanced.probeIgnored")}</span>}
            <Select
              aria-label={t("campus.probe")} value={target.protocol}
              onChange={(event) =>
                updateTarget(index, { protocol: event.target.value as ProbeTarget["protocol"] })
              }
              options={[
                { value: "tcp", label: t("advanced.TCP") },
                { value: "udpDns", label: t("advanced.DNS") },
                { value: "icmp", label: t("advanced.Ping") },
              ]}
            />
            <TextInput
              aria-label={t("campus.host")} value={target.host}
              onChange={(event) => updateTarget(index, { host: event.target.value })}
              className="font-mono text-[13px]"
              placeholder={school === "fudan" ? t("advanced.exampleHost") : undefined}
            />
            <TextInput
              type="number"
              value={target.port}
              disabled={target.protocol === "icmp"}
              onChange={(event) => updateTarget(index, { port: Number(event.target.value) })}
              aria-label={t("setupCampus.port")}
            />
            <TextInput
              type="number"
              aria-label={t("campus.weight")} value={target.weight}
              onChange={(event) => updateTarget(index, { weight: Number(event.target.value) })}
            />
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                const nextTargets = draft.probeTargets.filter((_, targetIndex) => targetIndex !== index);
                onPatch({ probeTargets: nextTargets });
              }}
            >
              {t("common.remove")}
            </Button>
          </div>
        ))}
        <Button
          size="sm"
          variant="secondary"
          onClick={() =>
            onPatch({
              probeTargets: [
                ...draft.probeTargets,
                { name: t("setupCampus.customProbeName"), host: "", port: 443, protocol: "tcp", weight: 60, timeoutMs: 1500 },
              ],
            })
          }
        >
          {t("common.add")}
        </Button>
        <div className="rounded-lg border border-[var(--ok)]/20 bg-[var(--ok)]/5 px-2.5 py-1.5 text-[13px] leading-4 text-ink-muted">
          {t("setupCampus.pingRuleHint")}
        </div>
      </div>

      <Field label={t("setupCampus.campusCidrsLabel")}>
        <TextInput
          value={draft.campusCidrs}
          onChange={(event) => onPatch({ campusCidrs: event.target.value })}
          className="font-mono text-[13px]"
        />
      </Field>

      <div className="flex flex-wrap gap-4">
        <Switch
          checked={draft.autoDetectCampus}
          onChange={(autoDetectCampus) => {
            onPatch({ autoDetectCampus });
          }}
          label={t("setupCampus.campusDetect")}
        />
        {draft.managed && protocol === "easyconnect" ? (
          <Switch
            checked={draft.proxyAll}
            onChange={(proxyAll) => {
              onPatch({ proxyAll });
            }}
            label={t("setupCampus.proxyAll")}
            description={t("setupCampus.proxyAllHint")}
          />
        ) : null}
      </div>
    </div>
  );
}
