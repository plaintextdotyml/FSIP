// Number, size, date and time formats through Intl, in the UI language.
import { language } from "./i18n/index.js";
import { t } from "./i18n/index.js";

const UNITS = ["B", "kB", "MB", "GB", "TB"];

/// Integer or decimal number.
export function number(n, digits = 0) {
  return new Intl.NumberFormat(language(), { maximumFractionDigits: digits }).format(n);
}

/// Amount in a currency (decimal string from the core): "$19.99", "19,99 €", "¥1,200".
export function money(amount, currency) {
  const n = Number(amount);
  if (!Number.isFinite(n))
    return `${amount} ${currency}`;
  try {
    return new Intl.NumberFormat(language(), { style: "currency", currency }).format(n);
  }
  catch {
    return `${amount} ${currency}`;
  }
}

/// Bytes, decimal like file managers: "412 MB", "1.2 GB".
export function bytes(n) {
  let v = Math.max(0, Number(n) || 0);
  let i = 0;
  while (v >= 1000 && i < UNITS.length - 1) {
    v /= 1000;
    i++;
  }
  return `${number(v, v < 10 && i > 0 ? 1 : 0)} ${UNITS[i]}`;
}

/// Transfer rate: "1.4 MB/s".
export function rate(bps) {
  return t("fmt.rate", { size: bytes(bps) });
}

/// Percentage 0–100 as text.
export function percent(p) {
  return new Intl.NumberFormat(language(), { style: "percent", maximumFractionDigits: 0 }).format(p / 100);
}

function toDate(v) {
  const d = typeof v === "number" ? new Date(v * 1000) : v ? new Date(v) : null;
  return d && !Number.isNaN(d.getTime()) ? d : null;
}

/// Date: "12 Dec 2026". Accepts Unix seconds or an RFC 3339 string.
export function date(v) {
  const d = toDate(v);
  return d ? new Intl.DateTimeFormat(language(), { day: "numeric", month: "short", year: "numeric" }).format(d) : "";
}

/// Clock time: "22:00".
export function clock(v) {
  const d = toDate(v);
  return d ? new Intl.DateTimeFormat(language(), { hour: "2-digit", minute: "2-digit" }).format(d) : "";
}

/// Relative time from Unix seconds: "2 minutes ago", "in 3 hours", "just now".
export function relative(unix) {
  const s = Math.round(unix - Date.now() / 1000);
  const abs = Math.abs(s);
  if (abs < 45)
    return t("fmt.justNow");
  const rtf = new Intl.RelativeTimeFormat(language(), { numeric: "auto" });
  if (abs < 3600)
    return rtf.format(Math.round(s / 60), "minute");
  if (abs < 86400)
    return rtf.format(Math.round(s / 3600), "hour");
  return rtf.format(Math.round(s / 86400), "day");
}

/// Remaining time in seconds: "40 s", "3 min", "1 h 5 min".
export function duration(sec) {
  const s = Math.max(0, Math.round(sec));
  if (s < 60)
    return t("fmt.sec", { n: Math.max(1, s) });
  if (s < 3600)
    return t("fmt.min", { n: Math.round(s / 60) });
  return t("fmt.hmin", { h: Math.floor(s / 3600), m: Math.round((s % 3600) / 60) });
}

/// Countdown "m:ss".
export function countdown(sec) {
  const s = Math.max(0, Math.round(sec));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/// Joined list: "a, b and c".
export function list(items) {
  return new Intl.ListFormat(language(), { style: "long", type: "conjunction" }).format(items.map(String));
}
