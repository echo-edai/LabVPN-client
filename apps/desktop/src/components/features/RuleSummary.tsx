import { AlertTriangle, CheckCircle2, Layers, RefreshCw, Route } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, Card, CardHeader, CodeBlock, Segmented } from "@/components/ui";
import { useAppStore } from "@/stores/app";

export function RuleSummary() {
  const { t, config, preview, loadPreview } = useAppStore();
  const [previewTab, setPreviewTab] = useState<"rules" | "yaml">("rules");
  const [showPreview, setShowPreview] = useState(false);
  useEffect(() => { void loadPreview(); }, [config, loadPreview]);
  return (
    <div className="space-y-5">
      <Card>
        <CardHeader title={t("merge.summary")} icon={<Layers size={15} />} />
        <div className="grid grid-cols-2 gap-3">
          {[
            { label: t("merge.ruleCount"), value: preview?.stats.ruleCount ?? "—" },
            { label: t("merge.groupCount"), value: preview?.stats.groupCount ?? "—" },
            { label: t("merge.providerCount"), value: preview?.stats.providerCount ?? "—" },
            {
              label: t("settings.tunMode"),
              value: preview ? (preview.stats.tunEnabled ? t("common.enabled") : t("common.disabled")) : "—",
            },
          ].map((item) => (
            <div key={item.label} className="rounded-xl border border-line bg-card px-3 py-2.5">
              <div className="text-[18px] font-semibold text-ink">{item.value}</div>
              <div className="text-[13px] text-ink-muted">{item.label}</div>
            </div>
          ))}
        </div>
        <div className="mt-4">
          <div className="mb-1.5 flex items-center justify-between">
            <span className="text-[13px] font-medium text-ink-soft">{t("merge.warnings")}</span>
            <Button size="sm" variant="ghost" icon={<RefreshCw size={11} />} onClick={() => void loadPreview()}>
              {t("common.refresh")}
            </Button>
          </div>
          {preview?.warnings.length ? (
            <div className="space-y-1">
              {preview.warnings.map((warning, index) => (
                <div key={index} className="flex items-start gap-1.5 text-[13px] leading-4 text-[var(--warn)]">
                  <AlertTriangle size={11} className="mt-0.5 shrink-0" />
                  <span>{warning}</span>
                </div>
              ))}
            </div>
          ) : (
            <div className="flex items-center gap-1.5 text-[13px] text-[var(--ok)]">
              <CheckCircle2 size={12} />
              {t("merge.noWarnings")}
            </div>
          )}
        </div>
      </Card>

      <Card>
        <CardHeader
          title={t("merge.preview")}
          icon={<Route size={15} />}
          actions={
            <>
              <Segmented
                size="sm"
                value={previewTab}
                onChange={setPreviewTab}
                options={[
                  { value: "rules", label: t("merge.previewTabRules") },
                  { value: "yaml", label: t("merge.previewTabYaml") },
                ]}
              />
              <Button size="sm" variant="ghost" onClick={() => setShowPreview((value) => !value)}>
                {showPreview ? t("common.hide") : t("common.show")}
              </Button>
            </>
          }
        />
        {showPreview ? (
          previewTab === "rules" ? (
            <CodeBlock language={t("merge.previewTabRules")} code={preview?.rules?.join("\n") ?? ""} maxHeight={320} />
          ) : (
            <CodeBlock code={preview?.yaml ?? ""} maxHeight={320} />
          )
        ) : (
          <div className="text-[13px] leading-5 text-ink-muted">{t("merge.configPreviewHint")}</div>
        )}
      </Card>
    </div>
  );
}
