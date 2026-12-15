// Colour scheme (system/light/dark, stored in the core).
const THEMES = ["system", "light", "dark"];
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
let pref = "system";

/** Applies the preference: `data-theme` always carries the effective scheme. */
export function applyTheme(value) {
  pref = THEMES.includes(value) ? value : "system";
  const dark = pref === "dark" || (pref === "system" && systemDark.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  document.documentElement.dataset.themePref = pref;
}

systemDark.addEventListener("change", () => {
  if (pref === "system")
    applyTheme(pref);
});

export function themePref() {
  return pref;
}
