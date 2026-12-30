import { useRef, useState } from "react";
import { TechnicalDetails } from "./TechnicalDetails";
import { FileCode2, SlidersHorizontal } from "lucide-react";
import { Badge, Button, Card, CardHeader, Field, Switch, Textarea, TextInput } from "@/components/ui";
import { cn } from "@/lib/cn";
import { mergeUniqueEntries, parseEntryList } from "@/lib/format";
import type { RoutingConfig } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function RuleSettings() {
  const { t, config, patchConfig, validateRules, presets: presetList } = useAppStore();
  const rules = useRef<HTMLTextAreaElement>(null);
  const [issues, setIssues] = useState<string[]>([]);
  if (!config) return null;
  const { preset, adblock, geoRules, enhancedRules, customRulesHighPriority: highPriority } = config.routing;
  const customRules = config.routing.customRules.join("\n");
  const extraDomains = mergeUniqueEntries(config.routing.extraCampusDomains, config.campusVpn.customProxyDomains).join(", ");
  const save = (patch: Partial<RoutingConfig>) => patchConfig((current) => ({
    ...current,
    routing: { ...current.routing, ...patch },
    campusVpn: patch.extraCampusDomains
      ? { ...current.campusVpn, customProxyDomains: patch.extraCampusDomains } : current.campusVpn,
  }));
  return (
    <>
      <Card>
        <CardHeader
          title={t("merge.preset")}
          subtitle={t("merge.presetSubtitle")}
          icon={<SlidersHorizontal size={15} />}
        />
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
          {presetList.map((item) => {
            const isKnownPreset =
              item.id === "smart" ||
              item.id === "minimal" ||
              item.id === "strict" ||
              item.id === "global" ||
              item.id === "direct";
            const label = isKnownPreset ? t(`merge.preset.${item.id}.label` as never) : item.label;
            const desc = isKnownPreset ? t(`merge.preset.${item.id}.desc` as never) : item.description;
            return (
              <button
                key={item.id} aria-pressed={preset === item.id}
                type="button"
                onClick={() => {
                  void save({ preset: item.id });
                }}
                className={cn(
                  "rounded-xl border p-3 text-left transition",
                  preset === item.id
                    ? "border-[var(--brand)]/50 bg-[var(--brand-soft)]"
                    : "border-line bg-card hover:border-line-strong",
                )}
              >
                <div className="flex items-center gap-2">
                  <span className="text-[13px] font-semibold text-ink">{label}</span>
                  {item.recommended ? (
                    <Badge tone="brand" className="!px-1.5 !py-0 !text-[13px]">
                      {t("merge.recommended")}
                    </Badge>
                  ) : null}
                </div>
                <div className="mt-1 text-[13px] leading-4 text-ink-muted">{desc}</div>
              </button>
            );
          })}
        </div>
        <div className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
          <Switch
            checked={adblock}
            onChange={(next) => {
              void save({ adblock: next });
            }}
            label={t("merge.adblock")}
          />
          <Switch
            checked={geoRules}
            onChange={(next) => {
              void save({ geoRules: next });
            }}
            label={t("merge.geoRules")}
          />
          <Switch
            checked={enhancedRules}
            onChange={(next) => {
              void save({ enhancedRules: next });
            }}
            label={t("merge.enhancedRules")}
          />
          <Switch
            checked={highPriority}
            onChange={(next) => {
              void save({ customRulesHighPriority: next });
            }}
            label={t("merge.rulesHighPriority")}
            description={t("merge.rulesHighPriorityHint")}
          />
        </div>
        <div className="mt-4">
          <Field label={t("merge.extraDomains")} hint={t("setupCampus.extraDomainsHint")}>
            <TextInput
              key={extraDomains} defaultValue={extraDomains}
              onBlur={({ target }) => {
                if (target.value !== extraDomains) void save({ extraCampusDomains: parseEntryList(target.value) });
              }}
              className="font-mono text-[13px]"
              placeholder={t("merge.domainsExample")}
            />
          </Field>
        </div>
      </Card>
      <Card>
        <CardHeader
          title={t("merge.customRules")}
          subtitle={t("merge.customRulesHint")}
          icon={<FileCode2 size={15} />}
          actions={
            <Button
              size="sm"
              variant="ghost"
              onClick={async () => {
                const input = rules.current?.value ?? customRules;
                const result = await validateRules(input.split("\n").map((s) => s.trim()).filter(Boolean));
                setIssues(result?.warnings?.length ? result.warnings : result?.invalid ?? []);
              }}
            >
              {t("merge.validate")}
            </Button>
          }
        />
        {issues.length > 0 && <div role="alert" className="mb-3">
          {t("merge.rulesInvalid")}
          <TechnicalDetails raw={issues.join("\n")} />
        </div>}
        <Textarea
          ref={rules} key={customRules}
          defaultValue={customRules}
          onBlur={({ target }) => {
            if (target.value !== customRules) void save({ customRules: target.value.split("\n").map((s) => s.trim()).filter(Boolean) });
          }}
          rows={6} aria-label={t("merge.customRules")}
          placeholder={t("merge.example")}
        />
        <div className="mt-2 flex flex-wrap gap-1.5">
          {["DOMAIN", "DOMAIN-SUFFIX", "IP-CIDR", "GEOIP", "PROCESS-NAME", "RULE-SET"].map((type) => (
            <span key={type} className="chip font-mono text-[13px]">
              {type}
            </span>
          ))}
        </div>
      </Card>
    </>
  );
}
