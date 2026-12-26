import { Network, ShieldCheck } from "lucide-react";
import { useState } from "react";

import { Badge, Button, Card, CardHeader, Field, PasswordInput, Select, Switch, TextInput } from "@/components/ui";
import { gatewayOf, schoolOf } from "@/lib/campus";
import { campusPasswordKey } from "@/lib/constants";
import { mergeUniqueEntries, parseEntryList } from "@/lib/format";
import type { AppConfig } from "@/lib/types";
import { useAppStore } from "@/stores/app";

const server = gatewayOf("tongji", "motionpro");
const passwordKey = campusPasswordKey({ protocol: "motionpro", server });

/** 从同济单校切换时仅带入同济字段，复旦登录使用独立的默认值。 */
function initialProfile(config: AppConfig) {
  const current = config.campusVpn;
  if (schoolOf(current.server) !== "tongji") return config.tongjiVpn;
  return {
    enabled: false,
    managed: current.managed,
    socksPort: current.socksPort,
    username: current.username,
    domains: mergeUniqueEntries(current.customProxyDomains, config.routing.extraCampusDomains),
  };
}

export function DualCampusCard({ config, onSwitch }: { config: AppConfig; onSwitch: () => void }) {
  const t = useAppStore((state) => state.t);
  const envelope = useAppStore((state) => state.envelope);
  const patch = useAppStore((state) => state.patchConfig);
  const busy = useAppStore((state) => state.busy);
  const testVpn = useAppStore((state) => state.testVpn);
  const [draft, setDraft] = useState(() => initialProfile(config));
  const [domains, setDomains] = useState(() => draft.domains.join(", "));
  const [password, setPassword] = useState("");
  const [validate, setValidate] = useState(false);
  const current = config.campusVpn;
  const fromTongji = schoolOf(current.server) === "tongji";
  const incompatible = fromTongji && current.managed && (
    current.protocol !== "motionpro" || current.server.toLowerCase() !== server ||
    current.port !== 443 || current.portForwarding !== null
  );
  const saved = Boolean(envelope?.secretsPresent[passwordKey]);
  const invalidPort = (port: number) => !Number.isInteger(port) || port < 1 || port > 65535 ||
    [config.engine.mixedPort, config.engine.controllerPort].includes(port) ||
    (!fromTongji && (port === current.socksPort || String(port) === current.portForwarding?.bindAddress.split(":").pop()));
  const singleExit = ["global", "direct"].includes(config.routing.preset);

  // 和主连接一样在失焦时保存，未填齐时保留原来可用的单校配置。
  const persist = async (changes: Partial<typeof draft> = {}) => {
    const next = { ...draft, ...changes, username: draft.username.trim(), domains: parseEntryList(domains) };
    if (!envelope || (incompatible && next.enabled)) return false;
    if (next.enabled && (invalidPort(next.socksPort) ||
        (next.managed && (!next.username || (!saved && !password.trim()))))) return false;
    if (fromTongji && !next.enabled) return true;
    const secrets: Record<string, string> = {};
    if (next.enabled && next.managed && password.trim()) secrets[passwordKey] = password;
    const ok = await patch((latest) => {
      const primary = fromTongji ? { ...envelope.fudanDefaults } : { ...latest.campusVpn };
      if (fromTongji) {
        const taken = [next.socksPort, latest.engine.mixedPort, latest.engine.controllerPort];
        while (taken.includes(primary.socksPort)) primary.socksPort++;
      }
      return {
        ...latest,
        campusVpn: { ...primary, enabled: true },
        tongjiVpn: next,
        routing: fromTongji ? { ...latest.routing, extraCampusDomains: [] } : latest.routing,
      };
    }, { secrets });
    if (ok) {
      setPassword("");
      setValidate(false);
      if (fromTongji) onSwitch();
    }
    return ok;
  };

  const toggle = (changes: Partial<typeof draft>) => {
    setDraft({ ...draft, ...changes });
    if (changes.enabled === false || changes.managed === false) setPassword("");
    setValidate(false);
    void persist(changes);
  };

  return (
    <Card>
      <Switch
        checked={draft.enabled}
        disabled={Boolean(busy) || (incompatible && !draft.enabled)}
        onChange={(enabled) => toggle({ enabled })}
        label={<span className="inline-flex items-center gap-2"><Network size={15} />{t("dual.title")}</span>}
        description={t(incompatible ? "dual.solo" : fromTongji ? "dual.switchHint" : "dual.hint")}
      />
      {draft.enabled ? (
        <div className="mt-4 border-t border-line pt-4">
          <CardHeader
            title={t("dual.tongji")}
            subtitle={draft.managed ? server : "127.0.0.1"}
            actions={!config.tongjiVpn.enabled ? <Badge tone="warn">{t("dual.pending")}</Badge> : undefined}
          />
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <Field label={t("vpnCard.mode")}>
              <Select
                value={draft.managed ? "managed" : "reuse"}
                options={[
                  { value: "managed", label: "MotionPro" },
                  { value: "reuse", label: t("setupCampus.reuse") },
                ]}
                onChange={(event) => toggle({ managed: event.target.value === "managed" })}
              />
            </Field>
            <Field label={t("dual.port")} error={invalidPort(draft.socksPort) ? t("dual.portConflict") : undefined}>
              <TextInput type="number" min={1} max={65535} value={draft.socksPort}
                onChange={(event) => setDraft({ ...draft, socksPort: Number(event.target.value) })}
                onBlur={() => void persist()} />
            </Field>
            {draft.managed ? (
              <>
                <Field label={t("setupCampus.identityAccount")} required
                  error={validate && !draft.username.trim() ? t("setupCampus.identityAccountRequired") : undefined}>
                  <TextInput value={draft.username} autoComplete="username"
                    onChange={(event) => setDraft({ ...draft, username: event.target.value })}
                    onBlur={() => void persist()} />
                </Field>
                <Field label={t("setupCampus.identityPassword")} required
                  hint={t(saved ? "setupCampus.passwordSaved" : "setupCampus.passwordPlaceholder")}
                  error={validate && !saved && !password.trim() ? t("setupCampus.identityPasswordRequired") : undefined}>
                  <PasswordInput value={password} autoComplete="current-password"
                    placeholder={saved ? "••••••••" : undefined}
                    onChange={(event) => setPassword(event.target.value)}
                    onBlur={() => void persist()} />
                </Field>
              </>
            ) : null}
            <Field label={t("dual.domains")} optional className="sm:col-span-2">
              <TextInput value={domains} placeholder="library.example.org, lab.example.org"
                onChange={(event) => setDomains(event.target.value)} onBlur={() => void persist()} />
            </Field>
          </div>
          <div className="mt-4 flex flex-wrap items-center gap-3">
            <Button size="sm" variant="secondary" icon={<ShieldCheck size={14} />} disabled={Boolean(busy)}
              onClick={async () => {
                setValidate(true);
                if (await persist()) await testVpn(true);
              }}>
              {t("dual.test")}
            </Button>
            <span className={singleExit ? "hint text-err" : "hint"}>{t(singleExit ? "dual.needSplit" : "dual.detection")}</span>
          </div>
        </div>
      ) : null}
    </Card>
  );
}
