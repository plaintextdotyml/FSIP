// Connect a server: address of the admin interface and the one-time pairing code
// shown by `fsip-serverd setup` or `fsip-serverd admin pair`. The Server ID is
// compared; the server's own timestamp key is added to the root.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { busy, button, field, input, read } from "../form.js";
import { refreshProject } from "../main.js";
import { fail, toast } from "../ui.js";

/** Result of a connection as notes. */
export function serverNotes(v) {
  const out = [];
  if (v.info)
    out.push(h("div", { class: "note note-ok" }, svgIcon("check"), h("span", null, v.info.server_id ? t("server.idMatch") : t("server.fresh"))));
  if (v.online_trusted)
    out.push(h("div", { class: "note note-ok" }, svgIcon("check"), h("span", null, t("server.timestampByServer"))));
  else if (v.online_pending?.length)
    out.push(h("div", { class: "note note-warn" }, svgIcon("warning"), h("span", null, t("server.keysPending"))));
  for (const n of v.notes ?? [])
    out.push(h("p", { class: "text-muted text-s mono" }, n));
  return out;
}

export function serverConnectForm(app, onDone) {
  const result = h("div", { class: "connect-result" });
  const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
    field(t("server.url"), input("server-url", "", { placeholder: "https://store.example.de:8444" }), t("server.urlHint")),
    field(t("server.code"), input("server-code", "", { placeholder: "XXXX-XXXX-XXXX-XXXX-X", class: "input mono", autocomplete: "one-time-code" }), t("server.codeHint")),
    field(t("server.device"), input("server-device", app.state?.device ?? ""), t("server.deviceHint")));
  const go = button(t("server.connect"), "server-connect", async () => {
    const v = read(f);
    await busy(go, async () => {
      try {
        const r = await api.serverConnect(v["server-url"], v["server-code"], v["server-device"]);
        clear(result);
        result.append(...serverNotes(r));
        toast(t("server.connected"), "ok", t("server.connected.hint"));
        await refreshProject();
        onDone?.(r);
      }
      catch (e) {
        fail(e, f);
      }
    });
  }, "primary", "servers");
  return h("div", { class: "connect" }, f, h("div", { class: "form-actions" }, go), result);
}
