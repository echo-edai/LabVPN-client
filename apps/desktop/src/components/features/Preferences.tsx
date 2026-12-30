import { useNavigate } from "react-router-dom";
import { Button, Card, Segmented, Switch } from "@/components/ui";
import { serviceOutdated, serviceStopped } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import type { Language, ThemeMode, ThemePreset } from "@/lib/types";
import { useAppStore } from "@/stores/app";

const THEME_PRESET_SWATCHES: Array<{ id: ThemePreset; accent: string; bg: string }> = [
  { id: "watermelon", accent: "#f96b63", bg: "#3f7322" },
  { id: "claude", accent: "#d97757", bg: "#21201e" },
  { id: "cobalt", accent: "#4f8cff", bg: "#151b27" },
  { id: "emerald", accent: "#22b886", bg: "#121f1c" },
  { id: "violet", accent: "#9b7bff", bg: "#181526" },
  { id: "mono", accent: "#e4e4e7", bg: "#18181b" },
];

export function Preferences() {
  const { t, language, config, patchConfig, setLanguage, setThemeMode, themePreset, setThemePreset,
    busy, setAutostart, system, engine, installHelper, uninstallHelper, saving } = useAppStore();
  const navigate = useNavigate();
  if (!config) return null;
  const all = config.engine.tun.enabled;
  const installed = system?.helperInstalled;
  const stopped = serviceStopped(system);
  const outdated = !stopped && serviceOutdated(system);
  const renew = stopped || outdated;
  return (
    <>
      <Card className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2>{t("prefs.common")}</h2>
          <Button size="sm" onClick={() => navigate(ROUTES.wizard)}>{t("prefs.wizard")}</Button>
        </div>
        <div className="grid grid-cols-2 gap-7">
          <Switch
            checked={config.ui.tray}
            onChange={(tray) =>
              void patchConfig((current) => ({ ...current, ui: { ...current.ui, tray } }))
            }
            label={t("settings.tray")}
          />
          <Switch
            checked={config.ui.autoLaunch}
            disabled={Boolean(busy)}
            onChange={(autoLaunch) => void setAutostart(autoLaunch)}
            label={t("settings.autoLaunch")}
          />
        </div>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center justify-between gap-3">
            <span className="text-[13px] text-ink-soft">{t("settings.theme")}</span>
            <Segmented
              value={config.ui.theme}
              onChange={(theme: ThemeMode) => setThemeMode(theme)}
              options={[
                { value: "system", label: t("settings.themeSystem") },
                { value: "light", label: t("settings.themeLight") },
                { value: "dark", label: t("settings.themeDark") },
              ]}
            />
          </div>
          <div className="flex items-center justify-between gap-3">
            <span className="text-[13px] text-ink-soft">{t("settings.language")}</span>
            <Segmented
              value={language}
              onChange={(nextLang: Language) => setLanguage(nextLang)}
              options={[
                { value: "zh-CN", label: t("common.zh") },
                { value: "en-US", label: t("common.en") },
              ]}
            />
          </div>
        </div>
        <div className="space-y-2">
          <div className="text-[13px] text-ink-soft">{t("settings.themePreset")}</div>
          <div className="grid grid-cols-3 gap-2 xl:grid-cols-6">
            {THEME_PRESET_SWATCHES.map((preset) => {
              const selected = themePreset === preset.id;
              return (
                <button
                  key={preset.id}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => setThemePreset(preset.id)}
                  className={`flex items-center gap-2 rounded-lg border px-2.5 py-2 text-left text-[13px] transition ${
                    selected
                      ? "border-brand bg-[var(--brand-soft)] font-medium text-ink"
                      : "border-line bg-card text-ink-soft hover:border-line-strong hover:text-ink"
                  }`}
                >
                  <span
                    className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full border border-white/15"
                    style={{ backgroundColor: preset.bg }}
                  >
                    <span
                      className="h-2.5 w-2.5 rounded-full"
                      style={{ backgroundColor: preset.accent }}
                    />
                  </span>
                  <span className="leading-tight">{t(`themePreset.${preset.id}`)}</span>
                </button>
              );
            })}
          </div>
        </div>
      </Card>
      <Card className="space-y-4">
        <h2>{t("prefs.scope")}</h2>
        <fieldset className="grid grid-cols-2 gap-3" disabled={Boolean(busy || saving)} aria-label={t("prefs.scope")}>
          {[true, false].map((enabled) => <label className="choice horizontal" key={String(enabled)}>
            <input name="scope" type="radio" checked={enabled ? all : !all && config.engine.systemProxy}
              onChange={() => void patchConfig((c) => ({
                ...c, engine: { ...c.engine, systemProxy: true, tun: { ...c.engine.tun, enabled } },
              }))} />
            {t(enabled ? "prefs.all" : "prefs.browser")}
          </label>)}
        </fieldset>
        {!all && !config.engine.systemProxy && <p className="muted">{t("prefs.manual")}</p>}
        {all && (system?.os === "windows" ? <p className="muted">{t("service.windows")}</p> :
          <div className="flex flex-wrap items-center gap-3">
            <span role="status">{t(!system ? "common.unknown" : stopped ? "prefs.stopped" : outdated ? "issue.serviceVersion" : installed ? "prefs.installed" : "prefs.missing")}</span>
            {renew && <Button size="sm" variant="primary" disabled={Boolean(engine?.running || busy)}
              loading={busy === "helper"} onClick={() => void installHelper()}>{t(stopped ? "prefs.reinstall" : "issue.updateService")}</Button>}
            <Button size="sm" variant={renew ? "ghost" : "secondary"} disabled={!system || Boolean(engine?.running || busy)}
              loading={!renew && busy === "helper"} onClick={() => installed ? void uninstallHelper() : void installHelper()}>
              {t(installed ? "prefs.remove" : "prefs.install")}
            </Button>
            {engine?.running && <span className="muted">{t("prefs.stopFirst")}</span>}
          </div>)}
      </Card>
    </>
  );
}
