// Connection loss on an open store page: 60 seconds of grace. The page stays as it
// is, a quiet status line says that the client reconnects, and buttons that need the
// store (install, buy, rate, write) are disabled. Back within the time: everything
// returns. Still gone: the page shows the offline state (`onLost`).
import { api } from "./api.js";
import { h, svgIcon } from "./shared/dom.js";
import { t } from "./shared/i18n/index.js";

const GRACE_MS = 60_000;
const CHECK_MS = 5_000;
const NEEDS_NET = ".stage .act:not(.act-local), .stage [data-action=buy], .stage .rating-section button, .stage .community button, .stage .community textarea";

/** Watches the connection of store `id` while `root` is in the document. */
export function connectionGrace(root, id, onLost) {
  let since = 0;
  let line = null;
  const disable = (on) => {
    for (const el of root.querySelectorAll(NEEDS_NET)) {
      if (on && !el.disabled) {
        el.disabled = true;
        el.dataset.grace = "1";
      }
      else if (!on && el.dataset.grace) {
        el.disabled = false;
        delete el.dataset.grace;
      }
    }
  };
  const check = async () => {
    if (!document.contains(root)) {
      clearInterval(timer);
      return;
    }
    const s = (await api.servers().catch(() => [])).find((x) => x.id === id);
    const lost = s?.connection === "unreachable";
    if (lost && !since) {
      since = Date.now();
      line = h("div", { class: "grace-line", role: "status" }, svgIcon("cloud-off"), h("span", null, t("grace.reconnecting")));
      root.prepend(line);
      root.classList.add("is-grace");
    }
    if (lost)
      disable(true);
    if (!lost && since) {
      since = 0;
      line?.remove();
      line = null;
      root.classList.remove("is-grace");
      disable(false);
    }
    if (lost && Date.now() - since >= GRACE_MS) {
      clearInterval(timer);
      onLost();
    }
  };
  const timer = setInterval(check, CHECK_MS);
  document.addEventListener("fsip-servers", check, { once: false });
  return () => clearInterval(timer);
}
