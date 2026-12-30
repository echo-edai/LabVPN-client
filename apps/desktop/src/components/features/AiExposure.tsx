import { Globe2, Plus, RefreshCw, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button, Card, CardHeader, TextInput } from "@/components/ui";
import { useAppStore } from "@/stores/app";
import { AiTimeline } from "./AiTimeline";

export function AiExposure() {
  const { t, aiExposure, analytics, updateAiDomains, loadAiExposure } = useAppStore();
  const [aiInput, setAiInput] = useState("");
  const [aiSaving, setAiSaving] = useState(false);
  const [selectedDomain, setSelectedDomain] = useState("");

  useEffect(() => {
    if (aiExposure && !aiExposure.domains.includes(selectedDomain)) {
      setSelectedDomain(aiExposure.domains[0] ?? "");
    }
  }, [aiExposure, selectedDomain]);

  const seriesByDomain = useMemo(() => {
    const map = new Map<string, NonNullable<typeof aiExposure>["series"][number]>();
    for (const item of aiExposure?.series ?? []) {
      map.set(item.domain, item);
    }
    return map;
  }, [aiExposure]);

  const aiDomains = analytics?.aiDomains ?? [];

  const addAiDomain = async () => {
    const value = aiInput.trim().toLowerCase();
    if (!value) return;
    setAiSaving(true);
    const ok = await updateAiDomains([...aiDomains, value]);
    setAiSaving(false);
    if (ok) setAiInput("");
  };

  const removeAiDomain = async (domain: string) => {
    setAiSaving(true);
    await updateAiDomains(aiDomains.filter((item) => item !== domain));
    setAiSaving(false);
  };

  return (
    <Card>
      <CardHeader
        title={t("analytics.aiExposureTitle")}
        subtitle={t("analytics.aiExposureHint")}
        icon={<Globe2 size={15} />}
        actions={
          <Button size="sm" variant="secondary" icon={<RefreshCw size={12} />} onClick={() => void loadAiExposure()}>
            {t("common.refresh")}
          </Button>
        }
      />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-[200px_minmax(0,1fr)]">
        <div className="space-y-1">
          {(aiExposure?.domains ?? []).map((domain) => {
            const series = seriesByDomain.get(domain);
            const recordCount = series?.records.length ?? 0;
            return (
              <button
                key={domain}
                type="button"
                aria-pressed={selectedDomain === domain}
                onClick={() => setSelectedDomain(domain)}
                className={`flex w-full items-center justify-between gap-1 rounded-lg px-2.5 py-1.5 text-left text-[13px] transition ${
                  selectedDomain === domain
                    ? "bg-[var(--brand-soft)] font-medium text-brand"
                    : "text-ink-soft hover:bg-card"
                }`}
              >
                <span className="truncate font-mono">{domain}</span>
                <span className="shrink-0 text-[13px] text-ink-muted">
                  {recordCount || "—"}
                </span>
              </button>
            );
          })}
          {(aiExposure?.domains ?? []).length === 0 ? (
            <div className="text-[13px] text-ink-muted">{t("analytics.noAiDomains")}</div>
          ) : null}
        </div>

        <AiTimeline selectedDomain={selectedDomain} />
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-line pt-3">
        <TextInput
          value={aiInput}
          onChange={(event) => setAiInput(event.target.value)}
          placeholder={t("analytics.example")}
          aria-label={t("analytics.addDomain")}
          className="min-w-[180px] flex-1 font-mono text-[13px]"
        />
        <Button
          size="md"
          variant="secondary"
          icon={<Plus size={13} />}
          disabled={aiSaving || !aiInput.trim()}
          onClick={() => void addAiDomain()}
        >
          {t("common.add")}
        </Button>
        <Button
          size="md"
          variant="secondary"
          icon={<X size={13} />}
          disabled={aiSaving || !selectedDomain}
          onClick={() => void removeAiDomain(selectedDomain)}
        >
          {t("analytics.removeDomain")}
        </Button>
      </div>
    </Card>
  );
}
