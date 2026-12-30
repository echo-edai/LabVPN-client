import { useEffect, useRef, useState } from "react";

import { Button, Field, TextInput } from "@/components/ui";
import { EVENTS } from "@/lib/constants";
import { api, IpcError, onEvent } from "@/lib/ipc";
import type { VpnAuthPrompt } from "@/lib/types";
import { useAppStore } from "@/stores/app";

function isExpiredAuthError(err: unknown): boolean {
  return (
    err instanceof IpcError &&
    (err.message.includes("结束") || err.message.toLowerCase().includes("expired"))
  );
}

export function VpnAuthDialog() {
  const t = useAppStore((state) => state.t);
  const dialog = useRef<HTMLDialogElement>(null);
  const promptRef = useRef<VpnAuthPrompt | null>(null);
  const [prompt, setPrompt] = useState<VpnAuthPrompt | null>(null);
  const [code, setCode] = useState("");
  const [sending, setSending] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const clearModal = () => {
    promptRef.current = null;
    setPrompt(null);
    setCode("");
    setErrorMsg(null);
    setSending(false);
  };

  useEffect(() => {
    const stopPrompt = onEvent<VpnAuthPrompt>(EVENTS.vpnAuth, (request) => {
      promptRef.current = request;
      setPrompt(request);
      setCode("");
      setErrorMsg(null);
      setSending(false);
    });
    const stopDone = onEvent<string>(EVENTS.vpnAuthDone, (id) => {
      if (promptRef.current?.id === id) {
        clearModal();
      }
    });
    return () => {
      stopPrompt();
      stopDone();
    };
  }, []);

  useEffect(() => {
    const node = dialog.current;
    if (prompt && node && !node.open) node.showModal();
    if (!prompt && node?.open) node.close();
  }, [prompt]);

  const answer = async (value: string | null) => {
    const active = promptRef.current;
    if (!active) return;
    if (value === null) {
      clearModal();
      void api.answerVpnAuth(active.id, null).catch(() => undefined);
      return;
    }
    if (sending) return;
    setSending(true);
    setCode("");
    setErrorMsg(null);
    try {
      await api.answerVpnAuth(active.id, value);
      if (promptRef.current?.id === active.id) {
        setCode("");
      }
    } catch (err) {
      if (promptRef.current?.id !== active.id) return;
      if (isExpiredAuthError(err)) {
        clearModal();
        return;
      }
      setErrorMsg(t("setupCampus.authRetry"));
      setSending(false);
    }
  };

  const label = prompt
    ? {
        sms: t("setupCampus.authSms"),
        totp: t("setupCampus.authTotp"),
        radius: t("setupCampus.authRadius"),
        device: t("setupCampus.authDevice"),
      }[prompt.kind]
    : undefined;

  return (
    <dialog
      ref={dialog}
      aria-labelledby="vpn-auth-title"
      className="fixed inset-0 m-auto w-[min(440px,calc(100%-2rem))] rounded-xl border border-line bg-[var(--bg-elev)] p-6 text-ink shadow-xl backdrop:bg-black/55"
      onCancel={(event) => {
        event.preventDefault();
        void answer(null);
      }}
    >
      {prompt && (
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (code.trim()) void answer(code.trim());
          }}
        >
          <h2 id="vpn-auth-title" className="text-base font-semibold">
            {t("setupCampus.authTitle")}
          </h2>
          {prompt.message?.trim() ? (
            <div className="scroll-slim max-h-40 overflow-y-auto rounded-lg border border-line bg-bg/80 p-3 font-mono text-xs leading-relaxed whitespace-pre-wrap text-ink-soft">
              {prompt.message}
            </div>
          ) : null}
          <Field label={label} error={errorMsg ?? undefined}>
            <TextInput
              autoFocus
              value={code}
              onChange={(event) => setCode(event.target.value)}
              autoComplete={prompt.kind === "device" ? "off" : "one-time-code"}
              inputMode={prompt.kind === "radius" || prompt.kind === "device" ? "text" : "numeric"}
              placeholder={prompt.kind === "device" ? t("setupCampus.deviceExample") : undefined}
              maxLength={128}
              required
              invalid={Boolean(errorMsg)}
              aria-invalid={Boolean(errorMsg)}
            />
          </Field>
          <div className="flex justify-end gap-2">
            <Button type="button" variant="secondary" onClick={() => void answer(null)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" variant="primary" loading={sending} disabled={!code.trim()}>
              {t("setupCampus.authSubmit")}
            </Button>
          </div>
        </form>
      )}
    </dialog>
  );
}
