import { Power, RefreshCw } from "lucide-react";

import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/app";

const workday = ["failed", "checking", "retrying", "resting"] as const;
type Pose = "idle" | "listening" | "online" | (typeof workday)[number];

/** 插画只辅助提示，操作名和状态文字始终可读。 */
export function Puppy({ pose, className }: { pose: Pose; className?: string }) {
  return <span aria-hidden="true" data-pose={pose} className={cn("puppy", className)} />;
}

export function WatermelonDay() {
  const t = useAppStore((state) => state.t);
  return (
    <section className="space-y-2">
      <h3 className="text-[12.5px] font-medium text-ink-soft">{t("watermelon.day")}</h3>
      <div className="grid grid-cols-4 gap-1.5">
        {workday.map((pose) => (
          <figure key={pose} className="text-center">
            <div className="puppy-paper flex aspect-[1.18] items-center rounded-xl p-1">
              <Puppy pose={pose} className="w-full" />
            </div>
            <figcaption className="mt-1.5 text-[11px] leading-tight text-ink-soft">
              {t(`watermelon.${pose}`)}
            </figcaption>
          </figure>
        ))}
      </div>
    </section>
  );
}

export function WatermelonPower({
  running,
  pose,
  disabled,
  onClick,
}: {
  running: boolean;
  pose: Exclude<Pose, "checking" | "resting">;
  disabled: boolean;
  onClick: () => void;
}) {
  const t = useAppStore((state) => state.t);
  const connecting = pose === "retrying" || pose === "listening";
  const label = running ? t("common.stop") : t("common.start");
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      title={label}
      className="puppy-paper puppy-power relative flex aspect-square w-[158px] shrink-0 items-center justify-center rounded-[30%] p-3 focus-visible:outline-offset-4"
    >
      <Puppy key={pose} pose={pose} className="w-full" />
      <span
        aria-hidden="true"
        className={cn(
          "absolute bottom-0 right-0 flex h-9 w-9 items-center justify-center rounded-full border-[3px] border-bg-elev",
          running && pose !== "failed" ? "bg-[var(--ok)]" : "bg-brand",
          "text-[var(--brand-ink)]",
        )}
      >
        {connecting ? <RefreshCw size={15} className="animate-spin" /> : <Power size={16} />}
      </span>
    </button>
  );
}
