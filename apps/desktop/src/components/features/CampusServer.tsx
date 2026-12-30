import { useState } from "react";
import { Button, Field, PasswordInput, Select, Switch, TextInput } from "@/components/ui";
import { gatewayOf, protocolOf, protocolsOf, schoolOf, pingTargetOf } from "@/lib/campus";
import { campusSessionKey, SECRET_KEYS } from "@/lib/constants";
import { requiresSingleSchool, tongjiServer } from "@/lib/schools";
import type { CampusVpnProtocol, ExistingVpn, ProbeTarget } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import type { CampusForm } from "@/stores/useCampusDraft";

export function CampusServer({ form }: { form: CampusForm }) {
  const { t, envelope, detectVpnBinary, clearVpnSession, busy } = useAppStore();
  const { draft: { primary: p, second, domains, totp }, edit, patch, choose } = form;
  const [detected, setDetected] = useState<ExistingVpn | null>(null);
  const school = schoolOf(p.server);
  const easy = p.protocol === "easyconnect";
  const session = envelope?.secretsPresent?.[campusSessionKey(p)];
  const ping = pingTargetOf(school, p.probeTargets);
  const labels = {
    atrust: school === "tongji" ? "setupCampus.atrustBackupProtocol" : "setupCampus.atrustProtocol",
    motionpro: "setupCampus.motionproProtocol", easyconnect: "setupCampus.easyconnectProtocol",
  } as const;
  const changeProtocol = (protocol: CampusVpnProtocol) => {
    const next = gatewayOf(school, protocol);
    const ip = /^[0-9.]+$/.test(p.server) || p.server.includes(":");
    const server = ip && protocol !== "easyconnect" ? gatewayOf(protocol === "motionpro" ? "tongji" : "fudan", protocol)
      : protocolOf(p.server) && next ? next : p.server;
    patch({ primary: { ...p, protocol, server, serverIpOverride: null, binaryPath: null }, password: "", totp: "" });
  };
  const setPing = (host: string) => {
    const base: ProbeTarget = ping ?? {
      name: t("setupCampus.customProbeName"), protocol: "icmp", host, port: 0, weight: 100, timeoutMs: 2000,
    };
    edit({ probeTargets: [{ ...base, host }, ...p.probeTargets.filter((item) => item !== ping)] });
  };
  return (
    <div className="space-y-4">
      {!second.enabled && school !== "other" &&
        <Button size="sm" onClick={() => choose("other")}>{t("campus.other")}</Button>}
      {requiresSingleSchool(p) && <Button size="sm" onClick={() => patch({
        primary: { ...p, server: tongjiServer, protocol: "motionpro", port: 443,
          loginDomain: "", portForwarding: null, serverIpOverride: null, binaryPath: null },
        password: "", totp: "",
      })}>{t("advanced.defaultSchool")}</Button>}
      <Switch label={t("campus.reuse")} checked={!p.managed} description={t("campus.manageHint")}
        onChange={(reuse) => patch({ primary: { ...p, managed: !reuse }, password: "", totp: "" })} />
      <div className="grid grid-cols-2 gap-4">
        <Field label={t("setupCampus.socksPort")}>
          <TextInput type="number" min={1} max={65535} value={p.socksPort} onChange={(e) => edit({ socksPort: +e.target.value })} />
        </Field>
        {p.managed && <>
          <Field label={t("setupCampus.protocol")} hint={t(easy ? "setupCampus.easyconnectHint"
            : p.protocol === "motionpro" ? "setupCampus.motionproHint"
            : school === "tongji" ? "setupCampus.atrustBackupHint" : "setupCampus.atrustHint")}>
            <Select value={p.protocol} onChange={(e) => changeProtocol(e.target.value as CampusVpnProtocol)}
              options={[...new Set([...protocolsOf(school), p.protocol])].map((value) => ({ value, label: t(labels[value]) }))} />
          </Field>
          <Field label={t("setupCampus.server")} error={form.invalid && !p.server.trim() && t("setupCampus.serverRequired")}>
            <TextInput readOnly={second.enabled} value={p.server} aria-invalid={form.invalid && !p.server.trim()}
              onChange={(e) => patch({ primary: { ...p, server: e.target.value }, password: "", totp: "" })}
              onBlur={() => { const protocol = protocolOf(p.server); if (protocol && protocol !== p.protocol) changeProtocol(protocol); }} />
          </Field>
          <Field label={t("setupCampus.port")}>
            <TextInput type="number" min={1} max={65535} value={p.port} onChange={(e) => edit({ port: +e.target.value })} />
          </Field>
          {p.protocol === "atrust" && <>
            <Field label={t("setupCampus.loginDomain")} hint={t("setupCampus.loginDomainHint")}>
              <TextInput value={p.loginDomain} onChange={(e) => edit({ loginDomain: e.target.value })} />
            </Field>
            <div className="space-y-2">
              <p>{t(session ? "campus.already" : "setupCampus.sessionEmpty")}</p>
              <Button disabled={!session || Boolean(busy) || form.dirty} onClick={() => void clearVpnSession()}>
                {t("setupCampus.clearSession")}
              </Button>
            </div>
          </>}
          {easy ? <>
            <Field label={t("setupCampus.serverIpOptional")} hint={t("setupCampus.serverIpHint")}>
              <TextInput value={p.serverIpOverride ?? ""} onChange={(e) => edit({ serverIpOverride: e.target.value })} />
            </Field>
            <Field label={t("setupCampus.totp")} hint={t(envelope?.secretsPresent?.[SECRET_KEYS.campusTotp]
              ? "setupCampus.totpSaved" : "setupCampus.totpHint")}>
              <PasswordInput value={totp} onChange={(e) => patch({ totp: e.target.value })} />
            </Field>
            <Field label={t("setupCampus.keepaliveHost")} hint={t("setupCampus.keepaliveHint")}>
              <TextInput value={p.keepaliveHost} onChange={(e) => edit({ keepaliveHost: e.target.value })} />
            </Field>
            <Field label={t("setupCampus.keepalivePort")}>
              <TextInput type="number" value={p.keepalivePort} onChange={(e) => edit({ keepalivePort: +e.target.value })} />
            </Field>
            <Field label={t("setupCampus.binary")} hint={t("setupCampus.detectHint")}>
              <TextInput value={p.binaryPath ?? ""} placeholder={t("setupCampus.binaryPlaceholder")}
                onChange={(e) => edit({ binaryPath: e.target.value })} />
            </Field>
            <div className="space-y-2">
              <Button onClick={async () => setDetected(await detectVpnBinary())}>{t("setupCampus.detect")}</Button>
              {detected && <p role="status" className="hint break-all">
                {t(detected.running ? "setupCampus.testOk" : "setupCampus.testFailed")} · {detected.socksPort ?? "—"} ·
                {detected.serviceLabel ?? "—"} · {detected.binaryPath ?? t("setupCampus.notFound")}
                {detected.binaryPath?.includes("Resources/bin") && t("setupCampus.builtinVersionBadge")}
              </p>}
            </div>
          </> : <p className="hint col-span-2">{t("setupCampus.builtinSidecarHint")}</p>}
        </>}
        {second.enabled && <>
          <Switch label={t("dual.tongji") + " · " + t("campus.reuse")} checked={!second.managed}
            onChange={(reuse) => patch({ second: { ...second, managed: !reuse }, password2: "" })} />
          <Field label={t("dual.port")}>
            <TextInput type="number" min={1} max={65535} value={second.socksPort}
              onChange={(e) => patch({ second: { ...second, socksPort: +e.target.value } })} />
          </Field>
          <Field label={t("dual.domains")} className="col-span-2" hint={t("dual.hint")}>
            <TextInput value={domains} onChange={(e) => patch({ domains: e.target.value })} />
          </Field>
        </>}
        <Field label={t("campusCard.pingTarget")} className="col-span-2"
          hint={t(school === "tongji" ? "campusCard.pingHintTongji" : "campusCard.pingHint")}>
          <TextInput value={ping?.host ?? ""} onChange={(e) => setPing(e.target.value)} />
        </Field>
      </div>
    </div>
  );
}
