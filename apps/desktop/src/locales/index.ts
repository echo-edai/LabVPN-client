import type { Language } from "@/lib/types";
import { enUS } from "./en-US";
import { zhCN, type MessageKey } from "./zh-CN";

export type { MessageKey };
export type CanonicalLanguage = "zh-CN" | "en-US";

const dictionaries: Record<CanonicalLanguage, Record<MessageKey, string>> = {
  "zh-CN": zhCN,
  "en-US": enUS,
};

/** 把任意大小写变体归一化为前端字典键（`zh-CN` / `en-US`）。 */
export function normalizeLanguage(language: string | null | undefined): CanonicalLanguage {
  if (language && language.toLowerCase().startsWith("en")) return "en-US";
  return "zh-CN";
}

/** 转为后端 serde 规范的 kebab-case 值（`zh-cn` / `en-us`）。 */
export function wireLanguage(language: Language): "zh-cn" | "en-us" {
  return normalizeLanguage(language) === "en-US" ? "en-us" : "zh-cn";
}

/** 翻译函数：缺失英文键回退中文。支持 `{name}` 占位符。 */
export function translate(
  language: Language,
  key: MessageKey,
  vars?: Record<string, string | number>,
): string {
  const normalized = normalizeLanguage(language);
  const dictionary = dictionaries[normalized] ?? zhCN;
  let text = dictionary[key] ?? zhCN[key] ?? key;
  if (vars) {
    for (const [name, value] of Object.entries(vars)) {
      text = text.replaceAll(`{${name}}`, String(value));
    }
  }
  return text;
}
