import { useState } from "react";

import { Button, Card, Field, Select, Switch, TextInput } from "@/components/ui";
import { appliesTo, type School } from "@/lib/campus";
import { cn } from "@/lib/cn";
import type { CampusPortForward, CampusVpnProtocol, PortForwardProtocol, ProbeTarget } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export interface CampusAdvancedDraft {
  managed: boolean;
  autoDetectCampus: boolean;
  skipWhenOnCampus: boolean;
  proxyAll: boolean;
  extraDomains: string;
  probeTargets: ProbeTarget[];
  campusCidrs: string;
  portForwarding: CampusPortForward | null;
}

export function CampusAdvancedCard({
  draft,
  protocol,
  school,
  onPatch,
  onCommit,
}: {
  draft: CampusAdvancedDraft;
  protocol: CampusVpnProtocol;
  school: School;
  onPatch: (patch: Partial<CampusAdvancedDraft>) => void;
  onCommit?: (patch?: Partial<CampusAdvancedDraft>) => void;
}) {
  const t = useAppStore((state) => state.t);
  const [advanced, setAdvanced] = useState(false);
  const extraDomainsHint = (
    {
      easyconnect: "setupCampus.extraDomainsHint",
      atrust: "setupCampus.atrustDomainsHint",
      motionpro: "setupCampus.motionproDomainsHint",
    } as const
  )[draft.managed ? protocol : "easyconnect"];

  const updateTarget = (index: number, patch: Partial<ProbeTarget>, commit = false) => {
    const nextTargets = draft.probeTargets.map((target, targetIndex) =>
      targetIndex === index ? { ...target, ...patch } : target,
    );
    onPatch({ probeTargets: nextTargets });
    if (commit) onCommit?.({ probeTargets: nextTargets });
  };

  return (
    <Card>
      <button
        type="button"
        className="flex w-full items-center justify-between text-left"
        aria-expanded={advanced}
        onClick={() => setAdvanced((value) => !value)}
      >
        <span className="text-[13px] font-semibold text-ink">{t("setupCampus.advanced")}</span>
        <span className="text-[11px] text-ink-muted">{advanced ? "−" : "+"}</span>
      </button>
      {advanced ? (
        <div className="mt-4 space-y-4">
          <Field
            label={t("setupCampus.extraDomains")}
            hint={t(extraDomainsHint)}
          >
            <TextInput
              value={draft.extraDomains}
              onChange={(event) => onPatch({ extraDomains: event.target.value })}
              onBlur={() => onCommit?.()}
              placeholder="science.org, nature.com"
              className="font-mono text-[12px]"
            />
          </Field>

          <div className="space-y-3 border-t border-line/60 pt-4">
            <Switch
              checked={draft.portForwarding !== null}
              onChange={(enabled) => {
                const patch = {
                  portForwarding: enabled
                    ? draft.portForwarding ?? {
                        protocol: "tcp" as PortForwardProtocol,
                        bindAddress: "127.0.0.1:9898",
                        remoteAddress: "10.10.98.98:80",
                      }
                    : null,
                };
                onPatch(patch);
                onCommit?.(patch);
              }}
              label={t("setupCampus.portForwarding")}
              description={t("setupCampus.portForwardingHint")}
            />
            {draft.portForwarding ? (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                <Field label={t("setupCampus.portForwardProtocol")}>
                  <Select
                    value={draft.portForwarding.protocol}
                    onChange={(event) => {
                      const patch = {
                        portForwarding: {
                          ...draft.portForwarding!,
                          protocol: event.target.value as PortForwardProtocol,
                        },
                      };
                      onPatch(patch);
                      onCommit?.(patch);
                    }}
                    options={[
                      { value: "tcp", label: "TCP" },
                      { value: "udp", label: "UDP" },
                    ]}
                  />
                </Field>
                <Field label={t("setupCampus.portForwardBind")}>
                  <TextInput
                    value={draft.portForwarding.bindAddress}
                    onChange={(event) =>
                      onPatch({
                        portForwarding: {
                          ...draft.portForwarding!,
                          bindAddress: event.target.value,
                        },
                      })
                    }
                    onBlur={() => onCommit?.()}
                    placeholder="127.0.0.1:9898"
                    className="font-mono text-[12px]"
                  />
                </Field>
                <Field label={t("setupCampus.portForwardRemote")}>
                  <TextInput
                    value={draft.portForwarding.remoteAddress}
                    onChange={(event) =>
                      onPatch({
                        portForwarding: {
                          ...draft.portForwarding!,
                          remoteAddress: event.target.value,
                        },
                      })
                    }
                    onBlur={() => onCommit?.()}
                    placeholder="10.10.98.98:80"
                    className="font-mono text-[12px]"
                  />
                </Field>
              </div>
            ) : null}
          </div>

          <div className="space-y-2">
            {school === "tongji" ? <p className="hint">{t("setupCampus.fudanTargetsUnused")}</p> : null}
            {draft.probeTargets.map((target, index) => (
              <div
                key={index}
                className={cn(
                  "grid grid-cols-[0.9fr_1.3fr_0.6fr_0.5fr_auto] items-center gap-2",
                  !appliesTo(school, target) && "opacity-50",
                )}
              >
                <Select
                  value={target.protocol}
                  onChange={(event) =>
                    updateTarget(index, { protocol: event.target.value as ProbeTarget["protocol"] }, true)
                  }
                  options={[
                    { value: "tcp", label: "TCP" },
                    { value: "udpDns", label: "DNS" },
                    { value: "icmp", label: "Ping" },
                  ]}
                />
                <TextInput
                  value={target.host}
                  onChange={(event) => updateTarget(index, { host: event.target.value })}
                  onBlur={() => onCommit?.()}
                  className="font-mono text-[11.5px]"
                  placeholder={school === "fudan" ? "10.176.52.2" : undefined}
                />
                <TextInput
                  type="number"
                  value={target.port}
                  disabled={target.protocol === "icmp"}
                  onChange={(event) => updateTarget(index, { port: Number(event.target.value) })}
                  onBlur={() => onCommit?.()}
                  title={target.protocol === "icmp" ? "Ping" : "Port"}
                />
                <TextInput
                  type="number"
                  value={target.weight}
                  onChange={(event) => updateTarget(index, { weight: Number(event.target.value) })}
                  onBlur={() => onCommit?.()}
                />
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => {
                    const nextTargets = draft.probeTargets.filter((_, targetIndex) => targetIndex !== index);
                    onPatch({ probeTargets: nextTargets });
                    onCommit?.({ probeTargets: nextTargets });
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
            <div className="rounded-lg border border-[var(--ok)]/20 bg-[var(--ok)]/5 px-2.5 py-1.5 text-[10.5px] leading-4 text-ink-muted">
              {t("setupCampus.pingRuleHint")}
            </div>
          </div>

          <Field label={t("setupCampus.campusCidrsLabel")}>
            <TextInput
              value={draft.campusCidrs}
              onChange={(event) => onPatch({ campusCidrs: event.target.value })}
              onBlur={() => onCommit?.()}
              className="font-mono text-[12px]"
            />
          </Field>

          <div className="flex flex-wrap gap-4">
            <Switch
              checked={draft.autoDetectCampus}
              onChange={(autoDetectCampus) => {
                onPatch({ autoDetectCampus });
                onCommit?.({ autoDetectCampus });
              }}
              label={t("setupCampus.campusDetect")}
            />
            <Switch
              checked={draft.skipWhenOnCampus}
              onChange={(skipWhenOnCampus) => {
                onPatch({ skipWhenOnCampus });
                onCommit?.({ skipWhenOnCampus });
              }}
              label={t("setupCampus.skipWhenOnCampus")}
            />
            {draft.managed && protocol === "easyconnect" ? (
              <Switch
                checked={draft.proxyAll}
                onChange={(proxyAll) => {
                  onPatch({ proxyAll });
                  onCommit?.({ proxyAll });
                }}
                label={t("setupCampus.proxyAll")}
                description={t("setupCampus.proxyAllHint")}
              />
            ) : null}
          </div>
        </div>
      ) : null}
    </Card>
  );
}
