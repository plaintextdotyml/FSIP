// DNS check before anything is changed: does the domain point to this server?
// If not: the exact record to add at the domain provider, a button to check again
// and an optional automatic check every 30 seconds.
import { api } from "../api.js";
import { clear, h } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { duration, list } from "../shared/format.js";
import { busy, button } from "../form.js";
import { copyText, fail } from "../ui.js";
import { note } from "./common.js";
import { wiz } from "./state.js";

const EVERY = 30;

/** DNS panel; `domain()` returns the current domain, `onChange(ok)` reports the state. */
export function dnsPanel(domain, onChange) {
  const box = h("div", { class: "dns-box field-wide", attrs: { "aria-live": "polite" } });
  let timer = null;
  let left = 0;
  const stop = () => {
    if (timer)
      clearInterval(timer);
    timer = null;
  };

  async function check(btn) {
    const d = domain();
    if (!d)
      return;
    const run = async () => {
      try {
        wiz.dns = await api.setupDns(d);
        paint();
      }
      catch (e) {
        fail(e);
      }
    };
    if (btn)
      await busy(btn, run);
    else
      await run();
  }

  function paint() {
    clear(box);
    const r = wiz.dns;
    if (!r)
      return;
    const ok = r.state === "ok";
    onChange(r.state);
    if (ok) {
      stop();
      box.append(note("ok", t("setup.dns.ok", { domain: r.domain, ips: list(r.found) })));
      return;
    }
    const key = `setup.dns.${r.state}`;
    const rows = r.records.map((rec) => h("tr", null,
      h("td", { class: "mono" }, rec.rtype),
      h("td", { class: "mono" }, rec.name),
      h("td", { class: "mono" }, rec.value),
      h("td", null, rec.rtype === "AAAA" ? h("span", { class: "badge badge-muted" }, t("setup.dns.optional")) : null),
      h("td", null, button(t("common.copy"), `dns-copy-${rec.rtype}`, () => copyText(rec.value), "quiet", "copy"))));
    const again = button(t("setup.dnsAgain"), "dns-again", () => check(again), "", "refresh");
    const wait = button(t(timer ? "setup.dnsStop" : "setup.dnsWait"), "dns-wait", () => {
      if (timer) {
        stop();
        paint();
        return;
      }
      left = EVERY;
      timer = setInterval(() => {
        if (!document.contains(box)) {
          stop();
          return;
        }
        left -= 1;
        const c = box.querySelector(".dns-countdown");
        if (c)
          c.textContent = t("setup.dnsNext", { time: duration(left) });
        if (left <= 0) {
          left = EVERY;
          check(null);
        }
      }, 1000);
      paint();
    }, "quiet", "clock");
    const short = r.records[0]?.short ?? "";
    box.append(note("warn", t(key, { domain: r.domain, ips: list(r.found) }),
      h("span", { class: "text-s" }, t("setup.dns.fix")),
      h("table", { class: "table table-compact dns-records" },
        h("thead", null, h("tr", null, h("th", null, t("setup.dns.type")), h("th", null, t("setup.dns.name")), h("th", null, t("setup.dns.value")), h("th"), h("th"))),
        h("tbody", null, ...rows)),
      short && short !== "@" ? h("span", { class: "text-muted text-s" }, t("setup.dns.fixShort", { short })) : null,
      h("div", { class: "note-actions" }, again, wait, timer ? h("span", { class: "dns-countdown text-muted text-s" }, t("setup.dnsNext", { time: duration(left) })) : null)));
  }

  return { el: box, check, paint, stop };
}
