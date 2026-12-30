import { Wrench } from "lucide-react";
import { Button, Card, CardHeader, Field, Select, Switch, TextInput } from "@/components/ui";
import type { AppConfig } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function EngineSettings() {
  const { t, config, system, engine, busy, patchConfig, setSystemProxy } = useAppStore();
  if (!config) return null;
  const { mixedPort, controllerPort, tun } = config.engine;
  const numberField = (name: "mixedPort" | "controllerPort" | "mtu", value: number) => {
    const [min, max] = name === "mtu" ? [576, 9000] : [1024, 65535];
    return (
      <Field label={t(`settings.${name}`)}>
        <TextInput key={value} type="number" defaultValue={value} min={min} max={max}
          onBlur={({ target }) => {
            const next = target.valueAsNumber;
            if (!target.validity.valid || !Number.isInteger(next)) target.value = String(value);
            else if (next !== value) void patchConfig((c) => ({
              ...c, engine: { ...c.engine, ...(name === "mtu"
                ? { tun: { ...c.engine.tun, mtu: next } } : { [name]: next }) },
            }));
          }} />
      </Field>
    );
  };
  return (
    <Card className="xl:col-span-2">
      <CardHeader title={t("settings.engine")} icon={<Wrench size={15} />} />
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
        {numberField("mixedPort", mixedPort)}
        {numberField("controllerPort", controllerPort)}
        {numberField("mtu", tun.mtu)}
        <Field label={t("settings.logLevel")}>
          <Select
            value={config.engine.logLevel}
            onChange={(event) =>
              void patchConfig((current) => ({
                ...current,
                engine: { ...current.engine, logLevel: event.target.value },
              }))
            }
            options={(["silent", "error", "warning", "info", "debug"] as const).map((level) => ({
              value: level,
              label: t(`advanced.${level}`),
            }))}
          />
        </Field>
        <Field label={t("settings.tunStack")}>
          <Select
            value={config.engine.tun.stack}
            onChange={(event) =>
              void patchConfig((current) => ({
                ...current,
                engine: {
                  ...current.engine,
                  tun: { ...current.engine.tun, stack: event.target.value as AppConfig["engine"]["tun"]["stack"] },
                },
              }))
            }
            options={[
              { value: "mixed", label: t("advanced.mixed") },
              { value: "system", label: t("advanced.system") },
              { value: "gvisor", label: t("advanced.gvisor") },
            ]}
          />
        </Field>
        <div className="space-y-3 sm:col-span-2 lg:col-span-4">
          <div className="grid grid-cols-1 gap-x-8 gap-y-3 sm:grid-cols-2">
            <Switch
              checked={config.engine.tun.enabled}
              onChange={(enabled) =>
                void patchConfig((current) => ({
                  ...current,
                  engine: { ...current.engine, tun: { ...current.engine.tun, enabled } },
                }))
              }
              label={t("settings.tunMode")}
              description={t("mode.tunHint")}
            />
            <Switch
              checked={config.engine.tun.dnsHijack}
              onChange={(dnsHijack) =>
                void patchConfig((current) => ({
                  ...current,
                  engine: { ...current.engine, tun: { ...current.engine.tun, dnsHijack } },
                }))
              }
              label={t("settings.dnsHijack")}
            />
            <Switch
              checked={config.engine.systemProxy}
              onChange={(systemProxy) =>
                void patchConfig((current) => ({ ...current, engine: { ...current.engine, systemProxy } }))
              }
              label={t("settings.systemProxy")}
            />
            <Switch
              checked={config.engine.allowLan}
              onChange={(allowLan) =>
                void patchConfig((current) => ({ ...current, engine: { ...current.engine, allowLan } }))
              }
              label={t("settings.allowLan")}
            />
            <Switch
              checked={config.engine.ipv6}
              onChange={(ipv6) =>
                void patchConfig((current) => ({ ...current, engine: { ...current.engine, ipv6 } }))
              }
              label={t("settings.ipv6")}
            />
            <p className="text-xs leading-5 text-ink-muted">{t("settings.conflictsHint")}</p>
            <div className="flex items-center justify-between gap-3 rounded-xl border border-line bg-card px-3 py-2">
              <span className="text-[13px] text-ink-muted">
                {system
                  ? t(system.systemProxyEnabled ? "status.systemProxyOn" : "status.systemProxyOff")
                  : t("settings.proxyStatusUnknown")}
              </span>
              <div className="flex gap-1">
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!engine?.running || Boolean(busy)}
                  onClick={() => void setSystemProxy(true)}
                >
                  {t("settings.proxyEnable")}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={!system?.systemProxyEnabled || Boolean(busy)}
                  onClick={() => void setSystemProxy(false)}
                >
                  {t("settings.proxyDisable")}
                </Button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </Card>
  );
}
