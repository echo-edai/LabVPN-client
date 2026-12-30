import { ArrowLeft, KeyRound, Network, Plus, ShieldAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { SshCredentials, type DraftState } from "@/components/features/SshCredentials";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { PageHeader } from "@/components/layout/PageHeader";
import { Button, Card, CardHeader, TextInput } from "@/components/ui";
import { ROUTES, SECRET_KEYS } from "@/lib/constants";
import type { SshTestResult } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function SetupSsh() {
  const { t, config, envelope, patchConfig, testSsh, busy } = useAppStore();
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
    if (Object.keys(secrets).length > 0) {
      setDraft((curr) => (curr ? { ...curr, password: "", passphrase: "" } : curr));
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
    return ok;
  };

  if (!draft) return null;

  return (
    <>
      <PageHeader title={t("nav.setupSsh")} subtitle={t("setupSsh.subtitle")} showSaveState actions={
        <Button
          variant="primary"
          icon={<KeyRound size={14} />}
          loading={busy === "ssh-test"}
          onClick={async () => {
            const ok = await persist();
            if (!ok) return;
            const result = await testSsh(draft.host.trim(), draft.port);
            setTestResult(result);
          }}
          disabled={!draft.host.trim() || Boolean(busy)}
        >
          {t("setupSsh.testBtn")}
        </Button>
      } />
      <div role="status">
        {testResult && <div className="mb-4">
          {t(testResult.ok ? "home.sshGood" : "home.sshBad")} · {t("format.delay", { ms: testResult.elapsedMs })}
          <TechnicalDetails raw={testResult.message} />
        </div>}
      </div>
      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <SshCredentials draft={draft} setDraft={setDraft} passwordSaved={passwordSaved} persist={persist} />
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
                    value={route} aria-label={t("ssh.target", { index: index + 1 })}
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
                    className="font-mono text-[13px]"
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
        </div>
        <div className="space-y-5">
          <Card className="bg-[var(--warn)]/5">
            <CardHeader title={t("setupSsh.howTitle")} icon={<ShieldAlert size={15} />} />
            <ul className="space-y-2 text-[13px] leading-5 text-ink-muted">
              <li>· {t("setupSsh.how1")}</li>
              <li>· {t("setupSsh.how2")}</li>
              <li>· {t("setupSsh.how3")}</li>
              <li>· {t("setupSsh.how4")}</li>
              <li>· {t("setupSsh.how5")}</li>
            </ul>
          </Card>

          <Card>
            <div className="text-[13px] font-semibold text-ink">{t("setupSsh.skipHint")}</div>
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
