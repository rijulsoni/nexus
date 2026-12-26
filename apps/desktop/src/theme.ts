import { api } from "./api";

export const THEMES = { system: "Like the system", light: "Light", dark: "Dark" } as const;
export type Theme = keyof typeof THEMES;
const THEME = "nexus.theme";
const system = matchMedia("(prefers-color-scheme: dark)");

export function readTheme(): Theme {
  const kept = localStorage.getItem(THEME);
  return kept === "light" || kept === "dark" ? kept : "system";
}
function apply() {
  const theme = readTheme();
  document.documentElement.dataset.theme = theme === "system" ? (system.matches ? "dark" : "light") : theme;
  // The frame of the window belongs to the system.
  void api.setTheme(theme === "system" ? null : theme).catch(() => {});
}
export function writeTheme(theme: Theme) {
  localStorage.setItem(THEME, theme);
  apply();
}
/** Before anything is drawn, and again when the system or another window changes. */
export function startTheme() {
  apply();
  system.addEventListener("change", apply);
  addEventListener("storage", (event) => event.key === THEME && apply());
}
