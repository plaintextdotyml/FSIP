// Settings: appearance (colour scheme, sidebar), downloads, privacy, environment.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { language, t } from "../shared/i18n/index.js";
import { fail, toast } from "../ui.js";
import { themePref } from "../shared/theme.js";
import { errorState, settingsGroup as group, spinner } from "../widgets.js";
import { tip } from "../shared/tip.js";
import { downloadsPanel, notificationsPanel, privacyPanel } from "./settings-downloads.js";

function switchRow(label, hint, checked, onChange) {
  const input = h("input", { type: "checkbox", checked, onChange: (e) => onChange(e.target.checked) });
  return h("label", { class: "switch" }, input, h("span", { class: "switch-track", attrs: { "aria-hidden": "true" } }), h("span", null, h("span", { class: "switch-label" }, label), hint ? h("span", { class: "switch-hint" }, hint) : null));
}

const THEMES = [["system", "set.theme.system", "monitor"], ["light", "set.theme.light", "sun"], ["dark", "set.theme.dark", "moon"]];

/** Colour scheme as a radio group (arrow keys move and select). */
function themePicker(current, onPick) {
  const buttons = [];
  const group = h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-labelledby": "theme-label" } });
  const select = (i, focus) => {
    buttons.forEach((b, j) => {
      b.setAttribute("aria-checked", String(i === j));
      b.tabIndex = i === j ? 0 : -1;
    });
    if (focus)
      buttons[i].focus();
    onPick(THEMES[i][0]);
  };
  THEMES.forEach(([value, key, ico], i) => {
    const on = value === current;
    const b = h("button", { class: "segment", role: "radio", attrs: { "aria-checked": String(on), tabindex: on ? "0" : "-1" }, onClick: () => select(i, false) }, svgIcon(ico), t(key));
    buttons.push(b);
    group.appendChild(b);
  });
  group.addEventListener("keydown", (e) => {
    const i = buttons.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d || i < 0)
      return;
    e.preventDefault();
    select((i + d + buttons.length) % buttons.length, true);
  });
  return group;
}

/** Countries offered in the picker (ISO 3166-1); names come from Intl. */
const COUNTRIES = ["AT", "AU", "BE", "BR", "CA", "CH", "CZ", "DE", "DK", "ES", "FI", "FR", "GB", "IE", "IN", "IT", "JP", "KR", "LU", "NL", "NO", "NZ", "PL", "PT", "SE", "US"];

/// Country for markets, age ratings and the country profile: own choice or the
/// region of the system language. Never derived from the IP address.
function countryRow(s, prefs) {
  const names = new Intl.DisplayNames([language()], { type: "region" });
  const list = [...new Set([...COUNTRIES, s.country, s.country_system])].sort();
  const select = h("select", { class: "input select", ariaLabel: t("set.country") },
    h("option", { value: "" }, t("set.countrySystem", { country: names.of(s.country_system) ?? s.country_system })),
    ...list.map((c) => h("option", { value: c }, names.of(c) ?? c)));
  select.value = prefs.country ?? "";
  select.addEventListener("change", () => {
    api.setUiPrefs({ ...prefs, country: select.value || null, region: null }).then(() => {
      prefs.country = select.value || null;
      prefs.region = null;
      toast(t("set.countrySaved"), "ok");
      document.dispatchEvent(new CustomEvent("fsip-settings-reload"));
    }, fail);
  });
  return [h("dt", null, t("set.country"), tip(t("set.countryHint"))), h("dd", null, select)];
}

/** Subdivisions where the country profile needs them (tax, California notices). */
const REGIONS = {
  US: ["AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "DC", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS", "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY", "NC", "ND", "OH", "OK", "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV", "WI", "WY"],
  CA: ["AB", "BC", "MB", "NB", "NL", "NS", "NT", "NU", "ON", "PE", "QC", "SK", "YT"],
};

/// State or province for countries whose profile needs it (US, CA). Shown only there.
function regionRow(s, prefs) {
  const country = prefs.country ?? s.country_system;
  const list = REGIONS[country];
  if (!list)
    return [];
  const select = h("select", { class: "input select", ariaLabel: t("set.region") },
    h("option", { value: "" }, t("set.regionNone")),
    ...list.map((c) => h("option", { value: `${country}-${c}` }, `${t(`region.${country}_${c}`)} (${c})`)));
  select.value = prefs.region ?? "";
  select.addEventListener("change", () => {
    api.setUiPrefs({ ...prefs, region: select.value || null }).then(() => {
      prefs.region = select.value || null;
      toast(t("set.countrySaved"), "ok");
    }, fail);
  });
  return [h("dt", null, t("set.region"), tip(t("set.regionHint"))), h("dd", null, select)];
}

/** Languages offered for store texts; names come from Intl. */
const LANGUAGES = ["de", "en", "es", "fr", "it", "nl", "pl", "pt"];

/// Language of store texts (section titles, descriptions): own choice or the system
/// languages. Falls back to the store's default, then English, then its first language.
function languageRow(s, prefs) {
  const names = new Intl.DisplayNames([language()], { type: "language" });
  const system = s.languages.map((l) => names.of(l) ?? l).join(", ");
  const list = [...new Set([...LANGUAGES, prefs.content_language].filter(Boolean))].sort();
  const select = h("select", { class: "input select", ariaLabel: t("set.contentLanguage") },
    h("option", { value: "" }, t("set.contentLanguageSystem", { languages: system })),
    ...list.map((l) => h("option", { value: l }, names.of(l) ?? l)));
  select.value = prefs.content_language ?? "";
  select.addEventListener("change", () => {
    api.setUiPrefs({ ...prefs, content_language: select.value || null }).then(() => {
      prefs.content_language = select.value || null;
      toast(t("set.contentLanguageSaved"), "ok");
    }, fail);
  });
  return [h("dt", null, t("set.contentLanguage"), tip(t("set.contentLanguageHint"))), h("dd", null, select)];
}

/** Segmented control as a radio group (arrow keys move and select). */
function segmented(labelId, options, current, onPick, disabled = false) {
  const buttons = [];
  const group = h("div", { class: "segmented", role: "radiogroup", attrs: { "aria-labelledby": labelId, "aria-disabled": disabled ? "true" : null } });
  const select = (i, focus) => {
    buttons.forEach((b, j) => {
      b.setAttribute("aria-checked", String(i === j));
      b.tabIndex = i === j ? 0 : -1;
    });
    if (focus)
      buttons[i].focus();
    onPick(options[i][0]);
  };
  options.forEach(([value, key], i) => {
    const on = value === current;
    const b = h("button", { class: "segment", role: "radio", disabled, attrs: { "aria-checked": String(on), tabindex: on ? "0" : "-1" }, onClick: () => select(i, false) }, t(key));
    buttons.push(b);
    group.appendChild(b);
  });
  group.addEventListener("keydown", (e) => {
    const i = buttons.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
    const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d || i < 0)
      return;
    e.preventDefault();
    select((i + d + buttons.length) % buttons.length, true);
  });
  return group;
}

/// Store designs (look@1): designs on, colours only or off; fonts, motion, videos.
/// With `ui.store_look.user_can_change: false` the policy decides.
function lookPanel(s, prefs) {
  const locked = !s.store_look_user;
  const save = (patch) => api.setUiPrefs({ ...prefs, ...patch }).then(() => {
    Object.assign(prefs, patch);
    toast(t("set.look.saved"), "ok");
  }, fail);
  const managed = locked ? h("p", { class: "text-muted text-s" }, t("set.look.managed")) : null;
  return group(t("set.look"), "store-designs",
    h("div", { class: "setting-row" },
      h("span", { class: "setting-title", attrs: { id: "look-designs-label" } }, t("set.look.designs"), tip(t("set.look.designsHint"))),
      segmented("look-designs-label", [["on", "set.look.on"], ["colors", "set.look.colors"], ["off", "set.look.off"]], prefs.store_designs ?? "on", (v) => save({ store_designs: v }), locked)),
    h("div", { class: "setting-row" },
      h("span", { class: "setting-title", attrs: { id: "look-motion-label" } }, t("set.look.motion"), tip(t("set.look.motionHint"))),
      segmented("look-motion-label", [["full", "set.look.full"], ["reduced", "set.look.reduced"], ["off", "set.look.none"]], prefs.store_motion ?? "full", (v) => save({ store_motion: v }), locked)),
    lockedSwitch(switchRow(t("set.look.fonts"), "", prefs.store_fonts !== false && s.store_look_fonts, (on) => save({ store_fonts: on })), locked || !s.store_look_fonts),
    lockedSwitch(switchRow(t("set.look.videos"), "", prefs.store_videos !== false && s.store_look_video, (on) => save({ store_videos: on })), locked || !s.store_look_video),
    managed);
}

function lockedSwitch(el, locked) {
  const input = el.querySelector("input");
  if (input && locked)
    input.disabled = true;
  return el;
}

/** @param {(theme: string) => void} setTheme @param {string | null} section group to scroll to */
export function settingsPage(root, setTheme, section = null) {
  const body = h("div", { class: "settings" }, spinner());
  root.append(h("header", { class: "page-head" }, h("div", { class: "page-title" }, h("h1", null, t("nav.settings")))), body);
  const yesNo = (v) => t(v ? "common.yes" : "common.no");
  document.addEventListener("fsip-settings-reload", () => {
    if (document.contains(body))
      load();
  });
  const load = () => Promise.all([api.settings(), api.uiPrefs()]).then(([s, prefs]) => {
    clear(body);
    const row = (k, v) => [h("dt", null, k), h("dd", { title: v }, v)];
    const collapse = switchRow(t("set.collapsed"), "", prefs.sidebar_collapsed, (on) => document.dispatchEvent(new CustomEvent("fsip-set-collapsed", { detail: on })));
    const sync = (e) => {
      if (!document.contains(collapse)) {
        document.removeEventListener("fsip-prefs", sync);
        return;
      }
      const input = collapse.querySelector("input");
      if (input)
        input.checked = !!e.detail.sidebar_collapsed;
    };
    document.addEventListener("fsip-prefs", sync);
    body.append(
      group(t("set.appearance"), "appearance",
        h("div", { class: "setting-row" },
          h("span", { class: "setting-title", attrs: { id: "theme-label" } }, t("set.theme")),
          themePicker(prefs.theme ?? themePref(), setTheme)),
        collapse),
      lookPanel(s, prefs),
      downloadsPanel(),
      notificationsPanel(),
      privacyPanel(prefs),
      group(t("set.rules"), "rules",
        h("div", { class: "rules-row" },
          switchRow(t("set.rulesAlways"), "", !!prefs.apply_country_rules, (on) => api.setUiPrefs({ ...prefs, apply_country_rules: on }).then(() => {
            prefs.apply_country_rules = on;
          }, fail)),
          tip(`${t("set.rulesHint")} ${t("legal.notAdvice")}`))),
      group(t("set.general"), "general", h("dl", { class: "kv" },
        ...languageRow(s, prefs),
        ...countryRow(s, prefs),
        ...regionRow(s, prefs),
        ...row(t("set.system"), s.platform),
        ...row(t("set.installRoot"), s.install_root),
        ...row(t("set.dataDir"), s.data_dir),
        ...row(t("set.version"), s.version))),
      group(t("set.security"), "security", h("dl", { class: "kv" },
        ...row(t("set.persistent"), s.persistent_login ? t("set.persistentYes") : t("set.persistentNo")),
        ...row(t("set.policyFile"), s.policy_file || t("common.none")),
        ...row(t("set.managed"), String(s.managed_servers)),
        ...row(t("set.ownServers"), yesNo(s.allow_user_servers)),
        ...row(t("set.httpLocal"), yesNo(s.allow_http_private)),
        ...row(t("set.deniedSteps"), s.denied_steps.join(", ") || t("common.none")))));
    if (section)
      body.querySelector(`#${CSS.escape(section)}-settings, #${CSS.escape(section)}`)?.scrollIntoView({ block: "start" });
  }, (e) => {
    clear(body);
    body.appendChild(errorState(e, load, t("set.loadFailed")));
  });
  load();
}
