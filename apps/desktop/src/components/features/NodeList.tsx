import { CircleCheck, CircleHelp, CircleX, Timer } from "lucide-react";
import { useState } from "react";
import { Button, Segmented, Select, TextInput } from "@/components/ui";
import { displayName, listNodes, regionKeys, speed, type Filter, type Region } from "@/lib/nodes";
import { useAppStore } from "@/stores/app";
import { useNodes } from "@/stores/nodes";

export function NodeList() {
  const { t, chooseNode, busy, engine, saving } = useAppStore();
  const { data, test, choosing, legacy } = useNodes();
  const [filter, setFilter] = useState<Filter>("all");
  const [region, setRegion] = useState<Region | "all">("all");
  const [search, setSearch] = useState("");
  const [original, setOriginal] = useState(false);
  const positions = new Map(data.nodes.map((n, i) => [n, i]));
  const list = listNodes(data.nodes, { filter, region, search, current: data.current, original: original || data.testing });
  const disabled = Boolean(busy || choosing || data.testing || saving);
  const nameOf = (name: string, i: number) => displayName(name, t("node.unnamed", { index: i + 1 }));
  return (
    <div>
      <div className="node-filters">
        <Segmented value={filter} onChange={setFilter}
          options={([ "all", "ok", "down" ] as const).map((value) => ({ value, label: t(`node.${value}`) }))} />
        <Select aria-label={t("node.region")} value={region} onChange={(e) => setRegion(e.target.value as typeof region)}
          options={[{ value: "all", label: t("node.region") },
            ...regionKeys.map((value) => ({ value, label: t(`node.region.${value}`) }))]} />
        <Select aria-label={t("node.order")} value={original ? "original" : "delay"} onChange={(e) => setOriginal(e.target.value === "original")}
          options={[{ value: "delay", label: t("node.delay") }, { value: "original", label: t("node.original") }]} />
        <TextInput type="search" placeholder={t("node.search")} aria-label={t("node.search")} value={search}
          onChange={(e) => setSearch(e.target.value)} />
      </div>
      {!list.length && <div role="status" className="py-8 text-center">
        {t("node.empty")}<Button variant="ghost" onClick={() => { setSearch(""); setFilter("all"); setRegion("all"); }}>
          {t("node.clear")}
        </Button>
      </div>}
      <ul className="divide-y divide-line">
        {list.map((node, i) => {
          const current = node.name === data.current;
          const name = nameOf(node.name, positions.get(node) ?? i);
          const grade = speed(node);
          const Icon = grade === "down" ? CircleX : grade === "testing" ? Timer : grade === "unknown" ? CircleHelp : CircleCheck;
          return (
            <li key={node.name + ":" + positions.get(node)} className={current ? "node-row selected" : "node-row"}>
              <div className="min-w-0 break-words font-medium">
                {name}
                {current && <span className="ml-2 text-[13px] text-brand">{t(engine?.running ? "node.current" : "node.pinned")}</span>}
              </div>
              <span className="text-right tabular-nums text-ink-soft">
                {node.status === "ok" && node.delay !== null ? t("format.delay", { ms: node.delay }) : "—"}
              </span>
              <span className="flex items-center gap-1.5 text-[13px]" data-grade={grade}>
                <Icon size={15} />{t(grade === "testing" ? "node.checking" : `node.${grade}`)}
              </span>
              <Button variant="ghost" size="sm" disabled={disabled || legacy} aria-label={t("node.testOne", { name })}
                onClick={() => void test([node.name])}>{t("node.test")}</Button>
              <Button size="sm" disabled={disabled || (current && data.mode === "manual")} aria-label={t("node.useOne", { name })}
                onClick={() => void chooseNode(node.name)}>{t("node.use")}</Button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
