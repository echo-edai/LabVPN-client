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
      <h3 className="text-[13px] font-medium text-ink-soft">{t("watermelon.day")}</h3>
      <div className="grid grid-cols-4 gap-1.5">
        {workday.map((pose) => (
          <figure key={pose} className="text-center">
            <div className="puppy-paper flex aspect-[1.18] items-center rounded-xl p-1">
              <Puppy pose={pose} className="w-full" />
            </div>
            <figcaption className="mt-1.5 text-[13px] leading-tight text-ink-soft">
              {t(`watermelon.${pose}`)}
            </figcaption>
          </figure>
        ))}
      </div>
    </section>
  );
}
