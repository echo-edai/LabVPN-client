import { Field, Select, Switch, TextInput } from "@/components/ui";
import type { PortForwardProtocol } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import type { CampusForm } from "@/stores/useCampusDraft";

export function CampusForward({ form }: { form: CampusForm }) {
  const { draft: { primary: draft }, edit: onPatch } = form;
  const t = useAppStore((s) => s.t);
  return (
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
              }}
              options={[
                { value: "tcp", label: t("advanced.TCP") },
                { value: "udp", label: t("advanced.UDP") },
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
              placeholder={t("campus.bindExample")}
              className="font-mono text-[13px]"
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
              placeholder={t("campus.remoteExample")}
              className="font-mono text-[13px]"
            />
          </Field>
        </div>
      ) : null}
    </div>
  );
}
