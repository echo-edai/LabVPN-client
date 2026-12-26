import { CheckCircle2, Info, Search, Stethoscope, TriangleAlert } from "lucide-react";
import { useState, type ReactNode } from "react";

import { Badge, Button, Card, CardHeader, TextInput, type Tone } from "@/components/ui";
import { cn } from "@/lib/cn";
import { GROUP } from "@/lib/constants";
import type { DiagnosticsResult } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export function outboundTone(outbound: string): Tone {
  if (outbound === GROUP.campus || outbound === GROUP.tongji) return "info";
  if (outbound === GROUP.proxy) return "brand";
  if (outbound === GROUP.ssh) return "warn";
  if (outbound === GROUP.adblock) return "err";
  if (outbound === "DIRECT") return "ok";
  return "muted";
}

export function DiagnosticsPanel({ className }: { className?: string }) {
  const t = useAppStore((state) => state.t);
  const diagnose = useAppStore((state) => state.diagnose);
  const busy = useAppStore((state) => Boolean(state.busy));
  const running = useAppStore((state) => Boolean(state.engine?.running));
  const [input, setInput] = useState("");
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<{ outcome: DiagnosticsResult; connected: boolean } | null>(null);

  const run = async () => {
    if (!input.trim() || pending || busy) return;
    setPending(true);
    const outcome = await diagnose(input.trim());
    setResult(outcome && { outcome, connected: running });
    setPending(false);
  };

  return (
    <Card className={className}>
      <CardHeader
        title={t("merge.diagnostics")}
        subtitle={running ? t("merge.diagnoseHintLive") : t("merge.diagnoseHint")}
        icon={<Stethoscope size={15} />}
      />
      <div className="flex gap-2">
        <TextInput
          value={input}
          aria-label={t("merge.diagnosePlaceholder")}
          placeholder={t("merge.diagnosePlaceholder")}
          onChange={(event) => setInput(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") void run();
          }}
        />
        <Button
          variant="primary"
          className="shrink-0"
          onClick={() => void run()}
          disabled={busy}
          loading={pending}
          icon={<Search size={14} />}
        >
          {t("merge.diagnose")}
        </Button>
      </div>
      {result ? <Outcome {...result} /> : null}
    </Card>
  );
}

function Outcome({ outcome, connected }: { outcome: DiagnosticsResult; connected: boolean }) {
  const t = useAppStore((state) => state.t);
  const needsApply = useAppStore((state) => state.needsApply);
  const { live } = outcome;
  const outbound = live?.chain[0] ?? outcome.outbound;
  const agrees = outbound === outcome.outbound;
  const rule = live
    ? live.rule || t("merge.noRules")
    : outcome.matched
      ? outcome.rule
      : t("merge.notMatched");

  return (
    <div role="status" className="mt-3 rounded-xl border border-line bg-card px-3 py-2.5">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <div className="truncate text-[12.5px] font-medium text-ink">{outcome.input}</div>
          <div className="truncate font-mono text-[10.5px] text-ink-muted" title={rule}>
            {rule}
          </div>
          {live && live.chain.length > 1 ? (
            <div className="break-words text-[11px] text-ink-soft">{live.chain.join(" → ")}</div>
          ) : null}
        </div>
        <Badge tone={outboundTone(outbound)} className="shrink-0">
          {outbound}
        </Badge>
      </div>
      <div className="mt-2 space-y-1 border-t border-line pt-2">
        {live?.error ? <Verdict tone="err">{t("merge.diagnoseUnreachable", { reason: live.error })}</Verdict> : null}
        {live && agrees ? <Verdict tone="ok">{t("merge.diagnoseAgrees")}</Verdict> : null}
        {live && !agrees ? (
          <Verdict tone="warn">{t("merge.diagnoseDiffers", { outbound: outcome.outbound })}</Verdict>
        ) : null}
        {live && needsApply ? <Verdict tone="warn">{t("merge.diagnosePending")}</Verdict> : null}
        {!live ? (
          <Verdict tone={connected ? "warn" : "muted"}>
            {t(connected ? "merge.diagnoseNoAnswer" : "merge.diagnoseOffline")}
          </Verdict>
        ) : null}
        {live && agrees
          ? null
          : outcome.notes.map((note) => (
              <div key={note} className="text-[10.5px] leading-4 text-ink-muted">
                · {note}
              </div>
            ))}
      </div>
    </div>
  );
}

const verdictStyle = {
  ok: { icon: CheckCircle2, color: "text-[var(--ok)]" },
  warn: { icon: TriangleAlert, color: "text-[var(--warn)]" },
  err: { icon: TriangleAlert, color: "text-[var(--err)]" },
  muted: { icon: Info, color: "text-ink-muted" },
};

function Verdict({ tone, children }: { tone: keyof typeof verdictStyle; children: ReactNode }) {
  const { icon: Icon, color } = verdictStyle[tone];
  return (
    <div className={cn("flex items-start gap-1.5 text-[11px] leading-4", color)}>
      <Icon size={12} className="mt-0.5 shrink-0" />
      <span className="min-w-0 break-words">{children}</span>
    </div>
  );
}
