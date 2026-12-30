import { Ban, BookOpen, CheckCircle2, GraduationCap, Landmark } from "lucide-react";
import { Field, PasswordInput, TextInput } from "@/components/ui";
import { choiceOf, requiresSingleSchool } from "@/lib/schools";
import { useAppStore } from "@/stores/app";
import type { CampusForm } from "@/stores/useCampusDraft";

const choices = [
  ["fudan", "setupCampus.schoolFudan", GraduationCap], ["tongji", "setupCampus.schoolTongji", Landmark],
  ["both", "setup.both", BookOpen], ["none", "setup.none", Ban],
] as const;

export function SchoolPicker({ form }: { form: CampusForm }) {
  const t = useAppStore((s) => s.t);
  const { draft: { primary, second }, choose } = form;
  const choice = choiceOf({ campusVpn: primary, tongjiVpn: second });
  const single = requiresSingleSchool(primary);
  return (
    <div className="space-y-4">
      <fieldset className="school-grid" aria-label={t("setup.school")}>
        {choices.map(([value, key, Icon]) => (
          <label key={value} className="choice">
            <input type="radio" className="sr-only" name="school" disabled={value === "both" && single} checked={choice === value} onChange={() => choose(value)} />
            <Icon size={26} strokeWidth={1.7} />
            {t(key)}
            {choice === value && <CheckCircle2 className="absolute right-2 top-2" size={17} />}
          </label>
        ))}
      </fieldset>
      {single && <p className="muted">{t("campus.keepSingle")}</p>}
      {choice === "other" && <p className="muted">{t("campus.external")}</p>}
      {form.invalid && form.numberError && <p className="text-err" role="alert">{t(form.numberError)}</p>}
      {choice === "none" ? <p className="muted">{t("setup.noCampus")}</p> : <>
        {!primary.managed && <p className="muted">{t("campus.reuseNote")}</p>}
        {primary.managed && primary.protocol === "atrust" && <p className="muted">
          {t(second.enabled ? "setup.dualFudan" : "setup.fudan")}
        </p>}
        {primary.managed && primary.protocol !== "atrust" && <Credentials form={form} />}
        {second.enabled && second.managed && <fieldset>
          <legend className="mb-2 font-semibold">{t("setup.dualTongji")}</legend>
          <Credentials form={form} secondary />
        </fieldset>}
      </>}
    </div>
  );
}

function Credentials({ form, secondary = false }: { form: CampusForm; secondary?: boolean }) {
  const t = useAppStore((s) => s.t);
  const { draft, patch, edit, invalid } = form;
  const identity = secondary || draft.primary.protocol === "motionpro";
  const saved = secondary ? form.saved2 : form.saved;
  const username = secondary ? draft.second.username : draft.primary.username;
  const password = secondary ? draft.password2 : draft.password;
  const missingId = invalid && !username.trim();
  const missingPassword = invalid && !saved && !password.trim();
  return (
    <div className="grid grid-cols-2 gap-4">
      <Field required label={t(identity ? "setupCampus.identityAccount" : "setupCampus.account")}
        error={missingId && t(identity ? "setupCampus.identityAccountRequired" : "setupCampus.usernameRequired")}>
        <TextInput id={secondary ? "account2" : "account"} value={username} autoComplete="username"
          invalid={missingId} aria-invalid={missingId} onChange={({ target }) => secondary
            ? patch({ second: { ...draft.second, username: target.value } }) : edit({ username: target.value })} />
      </Field>
      <Field required label={t(identity ? "setupCampus.identityPassword" : "setupCampus.password")}
        hint={t(saved ? "setupCampus.passwordSaved" : "setupCampus.passwordPlaceholder")}
        error={missingPassword && t(identity ? "setupCampus.identityPasswordRequired" : "setupCampus.passwordRequired")}>
        <PasswordInput value={password} autoComplete="current-password" invalid={missingPassword}
          aria-invalid={missingPassword} placeholder={saved ? "••••••••" : undefined}
          onChange={({ target }) => patch(secondary ? { password2: target.value } : { password: target.value })} />
      </Field>
    </div>
  );
}
