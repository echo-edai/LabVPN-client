import {
  ArrowLeft,
  CheckCircle2,
  KeyRound,
  Network,
  Plus,
  Server,
  ShieldAlert,
  TerminalSquare,
  XCircle,
} from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";

import { ConfigTabs } from "@/components/features/ConfigTabs";
import { PageHeader } from "@/components/layout/PageHeader";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  Field,
  PasswordInput,
  Segmented,
  Switch,
  TextInput,
} from "@/components/ui";
import { ROUTES, SECRET_KEYS } from "@/lib/constants";
import type { SshAuthType, SshTestResult } from "@/lib/types";
import { useAppStore } from "@/stores/app";

interface DraftState {
  enabled: boolean;
  host: string;
  port: number;
  username: string;
  auth: SshAuthType;
  password: string;
  keyPath: string;
  passphrase: string;
  routes: string[];
}

export function SetupSsh() {
  const t = useAppStore((state) => state.t);
  const config = useAppStore((state) => state.config);
  const envelope = useAppStore((state) => state.envelope);
  const patchConfig = useAppStore((state) => state.patchConfig);
  const testSsh = useAppStore((state) => state.testSsh);
  const busy = useAppStore((state) => state.busy);
  const navigate = useNavigate();

  const [draft, setDraft] = useState<DraftState | null>(null);
  const [testResult, setTestResult] = useState<SshTestResult | null>(null);

  useEffect(() => {
    if (!config) return;
    setDraft((prev) => ({
      enabled: config.sshProxy.enabled,
      host: config.sshProxy.host,
      port: config.sshProxy.port,
      username: config.sshProxy.username,
      auth: config.sshProxy.auth,
      password: prev?.password ?? "",
      keyPath: config.sshProxy.privateKeyPath ?? "",
      passphrase: prev?.passphrase ?? "",
      routes: config.sshProxy.routes.map((route) => route.value),
    }));
  }, [config]);

  const passwordSaved = envelope?.secretsPresent?.[SECRET_KEYS.sshPassword] ?? false;

  const persist = async (override?: Partial<DraftState>): Promise<boolean> => {
    if (!draft) return false;
    const next = { ...draft, ...override };
    const secrets: Record<string, string> = {};
    if (next.auth === "password" && next.password.trim()) {
      secrets[SECRET_KEYS.sshPassword] = next.password;
    }
    if (next.auth === "privateKey" && next.passphrase.trim()) {
      secrets[SECRET_KEYS.sshKeyPassphrase] = next.passphrase;
    }
    const ok = await patchConfig(
      (latest) => ({
        ...latest,
        sshProxy: {
          ...latest.sshProxy,
          enabled: next.enabled,
          host: next.host.trim(),
          port: next.port,
          username: next.username.trim(),
          auth: next.auth,
          privateKeyPath: next.auth === "privateKey" ? next.keyPath.trim() || null : null,
          passwordRef: next.auth === "password" ? SECRET_KEYS.sshPassword : null,
          privateKeyPassphraseRef:
            next.auth === "privateKey" ? SECRET_KEYS.sshKeyPassphrase : null,
          routes: next.routes
            .map((value) => value.trim())
            .filter(Boolean)
            .map((value) => ({ value })),
        },
      }),
      { secrets },
    );
    if (ok && Object.keys(secrets).length > 0) {
      setDraft((curr) => (curr ? { ...curr, password: "", passphrase: "" } : curr));
    }
    return ok;
  };

  if (!draft) return null;

  return (
    <>
      <ConfigTabs />
      <PageHeader
        eyebrow={t("configTabs.parallel")}
        title={t("setupSsh.title")}
        subtitle={t("setupSsh.subtitle")}
        showSaveState
        actions={<Badge tone="warn" icon={<TerminalSquare size={11} />}>ssh outbound</Badge>}
      />

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <Card>
            <CardHeader
              title={t("setupSsh.enable")}
              icon={<Server size={15} />}
              actions={
                <Switch
                  checked={draft.enabled}
                  onChange={(enabled) => {
                    setDraft({ ...draft, enabled });
                    void persist({ enabled });
                  }}
                />
              }
            />
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
              <Field label={t("setupSsh.host")} className="sm:col-span-2">
                <TextInput
                  value={draft.host}
                  onChange={(event) => setDraft({ ...draft, host: event.target.value })}
                  onBlur={() => void persist()}
                  placeholder={t("setupSsh.hostPlaceholder")}
                  className="font-mono text-[12px]"
                  disabled={!draft.enabled}
                />
              </Field>
              <Field label={t("setupSsh.port")}>
                <TextInput
                  type="number"
                  value={draft.port}
                  onChange={(event) => setDraft({ ...draft, port: Number(event.target.value) })}
                  onBlur={() => void persist()}
                  disabled={!draft.enabled}
                />
              </Field>
              <Field label={t("setupSsh.username")}>
                <TextInput
                  value={draft.username}
                  onChange={(event) => setDraft({ ...draft, username: event.target.value })}
                  onBlur={() => void persist()}
                  className="font-mono text-[12px]"
                  disabled={!draft.enabled}
                />
              </Field>
            </div>

            <div className="mt-4 flex flex-wrap items-center gap-3">
              <span className="label !mb-0">{t("setupSsh.authType")}</span>
              <Segmented
                value={draft.auth}
                onChange={(auth) => {
                  setDraft({ ...draft, auth });
                  void persist({ auth });
                }}
                options={[
                  { value: "password", label: t("setupSsh.password") },
                  { value: "privateKey", label: t("setupSsh.privateKey") },
                ]}
              />
            </div>

            <div className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
              {draft.auth === "password" ? (
                <Field
                  label={t("setupSsh.password")}
                  hint={passwordSaved ? t("setupSsh.passwordSaved") : undefined}
                >
                  <PasswordInput
                    value={draft.password}
                    onChange={(event) => setDraft({ ...draft, password: event.target.value })}
                    placeholder={
                      passwordSaved ? `•••••••• (${t("setupSsh.passwordSaved")})` : t("setupSsh.passwordPlaceholderNew")
                    }
                    onBlur={() => void persist()}
                    disabled={!draft.enabled}
                  />
                </Field>
              ) : (
                <>
                  <Field label={t("setupSsh.privateKey")} hint={t("setupSsh.privateKeyPlaceholder")}>
                    <TextInput
                      value={draft.keyPath}
                      onChange={(event) => setDraft({ ...draft, keyPath: event.target.value })}
                      placeholder="~/.ssh/id_ed25519"
                      onBlur={() => void persist()}
                      className="font-mono text-[12px]"
                      disabled={!draft.enabled}
                    />
                  </Field>
                  <Field label={t("setupSsh.passphrase")}>
                    <PasswordInput
                      value={draft.passphrase}
                      onChange={(event) => setDraft({ ...draft, passphrase: event.target.value })}
                      placeholder="Passphrase"
                      onBlur={() => void persist()}
                      disabled={!draft.enabled}
                    />
                  </Field>
                </>
              )}
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("setupSsh.routes")}
              subtitle={t("setupSsh.subtitleCard")}
              icon={<Network size={15} />}
              actions={
                <Button
                  size="sm"
                  variant="secondary"
                  icon={<Plus size={12} />}
                  onClick={() => setDraft({ ...draft, routes: [...draft.routes, ""] })}
                  disabled={!draft.enabled}
                >
                  {t("setupSsh.addRoute")}
                </Button>
              }
            />
            <div className="space-y-2">
              {draft.routes.length === 0 ? (
                <div className="hint">{t("setupSsh.routePlaceholder")}</div>
              ) : null}
              {draft.routes.map((route, index) => (
                <div key={index} className="flex items-center gap-2">
                  <TextInput
                    value={route}
                    onChange={(event) =>
                      setDraft({
                        ...draft,
                        routes: draft.routes.map((value, routeIndex) =>
                          routeIndex === index ? event.target.value : value,
                        ),
                      })
                    }
                    onBlur={() => void persist()}
                    placeholder={t("setupSsh.routePlaceholder")}
                    className="font-mono text-[12px]"
                    disabled={!draft.enabled}
                  />
                  <Button
                    size="sm"
                    variant="ghost"
                    className="shrink-0 whitespace-nowrap"
                    onClick={() => {
                      const routes = draft.routes.filter((_, i) => i !== index);
                      setDraft({ ...draft, routes });
                      void persist({ routes });
                    }}
                  >
                    {t("common.remove")}
                  </Button>
                </div>
              ))}
            </div>
          </Card>

          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              icon={<KeyRound size={14} />}
              loading={busy === "ssh-test"}
              onClick={async () => {
                const ok = await persist();
                if (!ok) return;
                const result = await testSsh(draft.host.trim(), draft.port);
                setTestResult(result);
              }}
              disabled={!draft.host.trim()}
            >
              {t("setupSsh.testBtn")}
            </Button>
          </div>
        </div>

        <div className="space-y-5">
          {testResult ? (
            <Card>
              <CardHeader
                title={testResult.ok ? t("toast.testOk") : t("toast.testFailed")}
                icon={
                  testResult.ok ? (
                    <CheckCircle2 size={15} className="text-[var(--ok)]" />
                  ) : (
                    <XCircle size={15} className="text-[var(--err)]" />
                  )
                }
              />
              <div className="text-[11.5px] text-ink-soft">{testResult.message}</div>
              <div className="mt-1 text-[10.5px] text-ink-muted">{testResult.elapsedMs} ms</div>
            </Card>
          ) : null}

          <Card className="bg-[var(--warn)]/5">
            <CardHeader title={t("setupSsh.howTitle")} icon={<ShieldAlert size={15} />} />
            <ul className="space-y-2 text-[11.5px] leading-5 text-ink-muted">
              <li>· {t("setupSsh.how1")}</li>
              <li>· {t("setupSsh.how2")}</li>
              <li>· {t("setupSsh.how3")}</li>
              <li>· {t("setupSsh.how4")}</li>
              <li>· {t("setupSsh.how5")}</li>
            </ul>
          </Card>

          <Card>
            <div className="text-[12.5px] font-semibold text-ink">{t("setupSsh.skipHint")}</div>
            <div className="mt-2 flex gap-2">
              <Button variant="secondary" size="sm" onClick={() => navigate(ROUTES.dashboard)}>
                {t("common.skip")}
              </Button>
            </div>
          </Card>
        </div>
      </div>

      <div className="mt-6 flex items-center justify-between">
        <Button variant="ghost" icon={<ArrowLeft size={14} />} onClick={() => navigate(ROUTES.dashboard)}>
          {t("nav.dashboard")}
        </Button>
      </div>
    </>
  );
}
