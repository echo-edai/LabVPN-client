import { useLayoutEffect, useState } from "react";
import { campusPasswordKey } from "@/lib/constants";
import { campusUpdates, changeSchool, schoolDraft, schoolNumberError, tongjiKey, type Choice, type SchoolDraft } from "@/lib/schools";
import type { CampusVpnConfig } from "@/lib/types";
import { useAppStore } from "./app";

export function useCampusDraft() {
  const config = useAppStore((s) => s.config!);
  const envelope = useAppStore((s) => s.envelope!);
  const patchConfig = useAppStore((s) => s.patchConfig);
  const [draft, setDraft] = useState(() => schoolDraft(config));
  const [dirty, setDirty] = useState(false);
  const [initial, setInitial] = useState(config);
  // 必须同步执行：晚一步就会盖掉用户刚做的选择。
  useLayoutEffect(() => {
    if (dirty) return;
    setInitial(config);
    setDraft(schoolDraft(config));
  }, [config, dirty]);
  const [invalid, setInvalid] = useState(false);
  const { primary, second } = draft;
  const numberError = schoolNumberError(draft, config);
  const saved = Boolean(envelope.secretsPresent?.[campusPasswordKey(primary)]);
  const saved2 = Boolean(envelope.secretsPresent?.[tongjiKey]);

  const patch = (changes: Partial<SchoolDraft>) => {
    setDraft((current) => ({ ...current, ...changes }));
    setDirty(true);
    setInvalid(false);
  };
  const edit = (changes: Partial<CampusVpnConfig>) => patch({ primary: { ...primary, ...changes } });
  const choose = (choice: Choice) => patch(changeSchool(draft, choice, envelope.fudanDefaults, config));
  const save = async (skip = false) => {
    const next = skip ? changeSchool(draft, "none", envelope.fudanDefaults, config) : draft;
    const account = primary.managed && primary.protocol !== "atrust";
    const invalidPrimary = primary.managed && (!primary.server.trim() ||
      (account && (!primary.username.trim() || (!saved && !draft.password.trim()))));
    const invalidSecond = second.enabled && second.managed && (!second.username.trim() || (!saved2 && !draft.password2.trim()));
    if (next.primary.enabled && (invalidPrimary || invalidSecond || numberError)) {
      setInvalid(true);
      requestAnimationFrame(() => document.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus());
      return false;
    }
    const { apply, secrets } = campusUpdates(next, initial);
    setDraft({ ...next, password: "", password2: "", totp: "" });
    const ok = await patchConfig(apply, { secrets });
    if (ok) {
      setDirty(false);
      setInvalid(false);
    }
    return ok;
  };
  return { draft, dirty, invalid, numberError, saved, saved2, patch, edit, choose, save };
}

export type CampusForm = ReturnType<typeof useCampusDraft>;
