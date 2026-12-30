import { Card, Field, PasswordInput, Segmented, Switch, TextInput } from "@/components/ui";
import type { SshAuthType } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export interface DraftState {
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

export function SshCredentials({ draft, setDraft, passwordSaved, persist }: {
  draft: DraftState;
  setDraft: (draft: DraftState) => void;
  passwordSaved: boolean;
  persist: (override?: Partial<DraftState>) => Promise<boolean>;
}) {
  const t = useAppStore((s) => s.t);
  return (
    <Card>
      <div className="mb-4">
        <Switch label={t("setupSsh.enable")}
          checked={draft.enabled}
          onChange={(enabled) => {
            setDraft({ ...draft, enabled });
            void persist({ enabled });
          }}
        />
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <Field label={t("setupSsh.host")} className="sm:col-span-2">
          <TextInput
            value={draft.host}
            onChange={(event) => setDraft({ ...draft, host: event.target.value })}
            onBlur={() => void persist()}
            placeholder={t("setupSsh.hostPlaceholder")}
            className="font-mono text-[13px]"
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
            className="font-mono text-[13px]"
            disabled={!draft.enabled}
          />
        </Field>
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-3">
        <span className="label !mb-0">{t("setupSsh.authType")}</span>
        <Segmented
          value={draft.auth}
          onChange={(auth) => {
            setDraft({ ...draft, auth, password: "", passphrase: "" });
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
                placeholder={t("ssh.keyExample")}
                onBlur={() => void persist()}
                className="font-mono text-[13px]"
                disabled={!draft.enabled}
              />
            </Field>
            <Field label={t("setupSsh.passphrase")}>
              <PasswordInput
                value={draft.passphrase}
                onChange={(event) => setDraft({ ...draft, passphrase: event.target.value })}
                placeholder={t("setupSsh.passphrase")}
                onBlur={() => void persist()}
                disabled={!draft.enabled}
              />
            </Field>
          </>
        )}
      </div>
    </Card>
  );
}
