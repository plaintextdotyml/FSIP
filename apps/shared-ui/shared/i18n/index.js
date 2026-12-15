// Text lookup shared by the FSIP apps. Every user-facing string lives in a table per
// language: the shared table (`./en.js`, texts of the shared modules) plus the
// table of the app, registered at start with `registerTables` (import the app's
// `i18n/setup.js` first). `t()` fills `{name}` placeholders with plain text, never
// markup. English is the default and the fallback.
import SHARED_EN from "./en.js";

/** @type {Record<string, Record<string, string>>} */
const TABLES = { en: { ...SHARED_EN } };
const FALLBACK = "en";

/// Adds the app's tables (`{ en: {...}, de: {...} }`); app keys win over shared keys.
export function registerTables(tables) {
  for (const [lang, table] of Object.entries(tables))
    TABLES[lang] = { ...(TABLES[lang] ?? {}), ...table };
  lang = pickLanguage(navigator.languages ?? [navigator.language]);
}

/// First supported language from a list of BCP 47 tags (`de-AT` → `de`); English otherwise.
export function pickLanguage(tags) {
  for (const tag of tags ?? []) {
    const base = String(tag).toLowerCase().split("-")[0];
    if (base in TABLES)
      return base;
  }
  return FALLBACK;
}

let lang = pickLanguage(navigator.languages ?? [navigator.language]);

/// Active language (also used as the locale for `Intl` formats).
export function language() {
  return lang;
}

/// Switches the language for texts created afterwards.
export function setLanguage(tags) {
  lang = pickLanguage(Array.isArray(tags) ? tags : [tags]);
  document.documentElement.lang = lang;
}

function raw(key) {
  return TABLES[lang]?.[key] ?? TABLES[FALLBACK][key];
}

/// Text for a key; `{name}` placeholders are replaced with the given values.
export function t(key, params = {}) {
  const text = raw(key) ?? key;
  return text.replace(/\{([a-z_]+)\}/gi, (m, k) => (k in params && params[k] !== null && params[k] !== undefined ? String(params[k]) : m));
}

/// Does a key exist? (For texts chosen from codes sent by the core.)
export function has(key) {
  return raw(key) !== undefined;
}

/// Text for a key, or `fallback` (already translated text from the core) if the key is unknown.
export function tOr(key, fallback, params = {}) {
  return has(key) ? t(key, params) : fallback;
}

/// Plural form by Intl rules: `t(key + ".one" | ".other")`.
export function tn(key, n, params = {}) {
  const form = new Intl.PluralRules(lang).select(n);
  const k = has(`${key}.${form}`) ? `${key}.${form}` : `${key}.other`;
  return t(k, { n: new Intl.NumberFormat(lang).format(n), ...params });
}
