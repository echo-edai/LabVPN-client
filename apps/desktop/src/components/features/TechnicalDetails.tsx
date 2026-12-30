import { CodeBlock } from "@/components/ui";
import { redact } from "@/lib/problems";
import { useAppStore } from "@/stores/app";

export function TechnicalDetails({ raw }: { raw?: string | null }) {
  const t = useAppStore((s) => s.t);
  if (!raw) return null;
  return (
    <details className="mt-2 min-w-0 text-[13px] text-ink-soft">
      <summary>{t("common.details")}</summary>
      <CodeBlock code={redact(raw)} language={t("common.details")} className="mt-2" maxHeight={160} />
    </details>
  );
}
