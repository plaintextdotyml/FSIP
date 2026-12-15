// Core errors as UI text: what happened (`err.<code>`) and what to do
// (`err.<code>.fix`), both from the text table. Unknown codes fall back to the
// English message of the core.
import { errorCode, errorParams, errorText } from "./api.js";
import { bytes, duration } from "./shared/format.js";
import { has, t } from "./shared/i18n/index.js";

/** Parameters prepared for display (sizes as text, nested codes translated). */
function display(code, p) {
  const out = { ...p };
  if (code === "disk_space") {
    out.needed = bytes(Number(p.needed));
    out.available = bytes(Number(p.available));
  }
  if (code === "not_connected" && p.reason)
    out.reason = has(`conn.${p.reason}`) ? t(`conn.${p.reason}`) : p.reason;
  if (code === "open_refused" && p.refusal && has(`open.${p.refusal}`))
    out.reason = t(`open.${p.refusal}`, p);
  return out;
}

/**
 * Text for an error: `title` (what happened), `fix` (what to do, may be empty),
 * `detail` (technical, English, for a disclosure).
 * @returns {{ code: string, title: string, fix: string, detail: string }}
 */
export function explain(e) {
  const code = errorCode(e);
  const params = display(code, errorParams(e));
  // Transport rules: an address in a network the client does not connect to has its own text.
  let shown = code === "transport_not_allowed" && params.reason === "host" ? "host_not_allowed" : code;
  // Links and codes: one text per reason (`err.link.sid_mismatch`, `err.redeem.code_exhausted`).
  if ((code === "link" || code === "redeem") && params.reason && has(`err.${code}.${params.reason}`))
    shown = `${code}.${params.reason}`;
  if (code === "redeem" && params.retry_after)
    params.wait = duration(Number(params.retry_after));
  const key = shown && has(`err.${shown}`) ? `err.${shown}` : "err.unknown";
  const fix = has(`${key}.fix`) ? t(`${key}.fix`, params) : "";
  return { code, title: t(key, params), fix, detail: errorText(e) };
}

/** Text for an error code alone (download jobs carry code + English message). */
export function explainCode(code, message) {
  const key = code && has(`err.${code}`) ? `err.${code}` : null;
  const title = key ? t(key, {}) : "";
  if (!key || /\{[a-z_]+\}/i.test(title))
    return { title: message || t("err.unknown"), fix: "" };
  return { title, fix: has(`${key}.fix`) ? t(`${key}.fix`) : "" };
}
