// Core errors as text: what happened (`err.<code>`) and what to do (`err.<code>.fix`).
import { errorCode } from "./api.js";
import { has, t } from "./shared/i18n/index.js";

/** @returns {{ code: string, title: string, fix: string, detail: string, field: string }} */
export function explain(e) {
  const code = errorCode(e);
  const params = e && typeof e === "object" && e.params && typeof e.params === "object" ? e.params : {};
  const key = code && has(`err.${code}`) ? `err.${code}` : "err.unknown";
  // A suggestion from the core (e.g. a path with /Users in front) replaces the general hint.
  const fix = params.suggestion && has(`${key}.suggest`) ? t(`${key}.suggest`, params)
    : has(`${key}.fix`) ? t(`${key}.fix`, params) : "";
  const detail = e && typeof e === "object" && "message" in e ? String(e.message) : String(e);
  return { code, title: t(key, params), fix, detail, field: params.field ?? "" };
}
