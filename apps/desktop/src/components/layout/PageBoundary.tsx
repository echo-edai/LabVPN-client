import { useRouteError } from "react-router-dom";
import { Button } from "@/components/ui";
import { TechnicalDetails } from "@/components/features/TechnicalDetails";
import { useAppStore } from "@/stores/app";
import { failureOf } from "@/lib/problems";

export function PageBoundary() {
  const raw = failureOf(useRouteError()).raw;
  const t = useAppStore((s) => s.t);
  return (
    <section className="mx-auto max-w-lg space-y-3 p-8" role="alert">
      <h1 className="text-xl font-semibold">{t("issue.page")}</h1>
      <p>{t("issue.pageHint")}</p>
      <Button variant="primary" onClick={() => window.location.reload()}>{t("issue.reload")}</Button>
      <TechnicalDetails raw={raw} />
    </section>
  );
}
