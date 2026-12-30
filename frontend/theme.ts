import type { Settings } from "./types";

export const colorKeys = ["bg", "surface", "raised", "input", "border", "text", "muted", "accent"] as const;
export type ColorKey = typeof colorKeys[number];
const accents: Record<string, string> = { Blue: "#4385ff", Teal: "#26a897", Violet: "#9568ed", Rose: "#d85b8c" };
const themes: Record<string, string> = {
  Dark: "dark", Light: "light", "High Contrast": "contrast", "Nord / Slate": "nord",
  "Terminal / Amber": "amber", System: "system", Graphite: "graphite", Forest: "forest", Dusk: "dusk"
};
export function applyTheme(settings: Settings, hidden: boolean): void {
  const root = document.documentElement;
  for (const key of colorKeys) root.style.removeProperty("--" + key);
  for (const key of ["accent-solid", "accent-soft", "accent-ink", "focus", "subtle"]) root.style.removeProperty("--" + key);
  const custom = settings.custom_themes.find(t => "custom:" + t.name === settings.theme);
  root.dataset.theme = themes[settings.theme] ?? "dark";
  root.dataset.accent = "default";
  root.dataset.background = settings.background.toLowerCase();
  root.dataset.glass = settings.glass && settings.glass_opacity < 100 && !settings.eco && !hidden ? "on" : "off";
  root.style.setProperty("--glass-opacity", Math.min(100, Math.max(50, settings.glass_opacity)) + "%");
  root.style.setProperty("--glass-blur", Math.min(12, Math.max(0, settings.glass_blur)) + "px");
  if (custom) {
    for (const key of colorKeys) if (/^#[0-9a-f]{6}$/i.test(custom.colors[key] ?? ""))
      root.style.setProperty("--" + key, custom.colors[key]);
    const accent = custom.colors.accent ?? "#7395ff";
    root.style.setProperty("--accent-solid", "color-mix(in srgb, " + accent + ", black 18%)");
    root.style.setProperty("--accent-soft", "color-mix(in srgb, " + accent + " 18%, var(--surface))");
    root.style.setProperty("--accent-ink", "#ffffff");
    root.style.setProperty("--focus", accent);
    root.style.setProperty("--subtle", "var(--muted)");
  }
  const locked = settings.contrast_lock && settings.theme === "High Contrast";
  const accent = locked ? "#ffe500" : accents[settings.accent];
  if (accent) {
    root.style.setProperty("--accent", accent);
    root.style.setProperty("--accent-solid", locked ? accent : "color-mix(in srgb, " + accent + ", black 18%)");
    root.style.setProperty("--accent-soft", "color-mix(in srgb, " + accent + " 18%, var(--surface))");
    root.style.setProperty("--accent-ink", locked ? "#000000" : "#ffffff");
    root.style.setProperty("--focus", accent);
  }
}
export function snapshotTheme(): Record<string, string> {
  const style = getComputedStyle(document.documentElement);
  return Object.fromEntries(colorKeys.map(k => {
    const value = style.getPropertyValue("--" + k).trim();
    return [k, /^#[0-9a-f]{6}$/i.test(value) ? value : "#777777"];
  }));
}
export function validThemeName(name: string): boolean {
  return name.length > 0 && name.length <= 40 && name !== "__preview" && !/[\\/:*?"<>|\x00-\x1f]/.test(name);
}
