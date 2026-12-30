import { useState, type ReactNode } from "react";
import { Link2 } from "lucide-react";
import { Button, Field, TextInput } from "@/components/ui";
import { validSubscriptionLink } from "@/lib/nodes";
import { TechnicalDetails } from "./TechnicalDetails";
import { useAppStore } from "@/stores/app";
import type { SavedSubscription } from "@/lib/types";

export function SubscriptionInput({ profile, onImported, wizard = false, children }: {
  profile?: SavedSubscription;
  onImported: (count: number) => void;
  wizard?: boolean;
  children?: ReactNode;
}) {
  const { t, busy, importSubscription, addSubscription, testSubscription } = useAppStore();
  const [url, setUrl] = useState(profile?.url ?? "");
  const [name, setName] = useState(profile?.name ?? "");
  const [invalid, setInvalid] = useState(false);
  const [failure, setFailure] = useState<{ title: "toast.saveFailed" | "toast.testFailed" | "toast.importFailed"; raw: string }>();
  const submit = async (action: "import" | "save" | "test") => {
    setFailure(undefined);
    const link = url.trim();
    if (!validSubscriptionLink(link)) {
      setInvalid(true);
      return;
    }
    const onError = (raw: string) => setFailure({ raw, title: action === "save" ? "toast.saveFailed"
      : action === "test" ? "toast.testFailed" : "toast.importFailed" });
    if (action === "test") return void testSubscription(link, onError);
    const ok = await (action === "save" ? addSubscription : importSubscription)(link, name.trim() || undefined, onError);
    if (ok) {
      setUrl("");
      setName("");
      onImported(useAppStore.getState().subscription?.proxyCount ?? 0);
    }
  };
  return (
    <form className="space-y-4" onSubmit={(e) => { e.preventDefault(); if (!busy) void submit("import"); }}>
      <p className="muted">{t("setup.linkHint")}</p>
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <TextInput type="password" autoComplete="off" aria-label={t("setup.link")} spellCheck={false}
            value={url} onChange={(e) => { setInvalid(false); setFailure(undefined); setUrl(e.target.value); }}
            placeholder={t("setup.placeholder")} className="min-h-12" invalid={invalid} aria-invalid={invalid} />
          {invalid && <p role="alert" className="mt-2 text-err">{t("sub.invalid")}</p>}
        </div>
        <Button type="submit" size="lg" variant="primary" disabled={!url.trim() || Boolean(busy)}
          loading={busy === "subscription"} icon={<Link2 size={18} />}>{t("setup.import")}</Button>
      </div>
      {failure && <div role="alert" className="text-err">
        {t(failure.title)}<TechnicalDetails raw={failure.raw} />
      </div>}
      {!wizard && <details open={Boolean(profile) || undefined}>
        <summary className="muted">{t("sub.more")}</summary>
        <div className="mt-3 space-y-3">
          <Field label={t("setupSubscription.nameLabel")} optional hint={t("setupSubscription.initHint")}>
            <TextInput value={name} onChange={(e) => setName(e.target.value)} placeholder={t("setupSubscription.namePlaceholder")} />
          </Field>
          <div className="flex gap-2">
            <Button disabled={Boolean(busy) || !url.trim()} loading={busy === "subscription-add"}
              onClick={() => void submit("save")}>{t("setupSubscription.saveOnly")}</Button>
            <Button disabled={Boolean(busy) || !url.trim()} loading={busy === "subscription-test"}
              onClick={() => void submit("test")}>{t("setupSubscription.test")}</Button>
          </div>
          {children}
        </div>
      </details>}
    </form>
  );
}
