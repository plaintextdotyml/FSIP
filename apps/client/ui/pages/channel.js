// "Update channel" of an installed item: stable by default; other channels
// (beta, alpha, dev) only when the item has them. Switching to a channel with a
// newer version is a normal update; a channel with only older versions never
// downgrades by itself (A7): the client offers a reinstall instead.
import { api } from "../api.js";
import { h } from "../shared/dom.js";
import { t, tOr } from "../shared/i18n/index.js";
import { dialog, fail, toast } from "../ui.js";

/** Display name of a channel ("Stable", "Beta", or the channel as sent). */
export function channelName(c) {
  return tOr(`chan.${c}`, c);
}

/** @param {{ server_id: string, item_id: string, name: string }} l */
export async function channelFlow(l, refresh = () => undefined) {
  let v;
  try {
    v = await api.channels(l.server_id, l.item_id);
  }
  catch (e) {
    fail(e);
    return;
  }
  const group = `chan-${Math.random().toString(36).slice(2)}`;
  const rows = v.options.map((o) => h("label", { class: "check channel-option" },
    h("input", { type: "radio", name: group, value: o.channel, checked: o.channel === v.following }),
    h("span", { class: "check-box check-radio", attrs: { "aria-hidden": "true" } }),
    h("span", null,
      h("span", { class: "check-label" }, channelName(o.channel), o.channel === v.default_channel ? ` (${t("chan.default")})` : ""),
      h("span", { class: "check-hint" }, t("chan.latest", { version: o.version })))));
  const box = h("fieldset", { class: "channel-list" }, h("legend", { class: "sr-only" }, t("chan.title", { name: l.name })), ...rows);
  const ok = await dialog(t("chan.title", { name: l.name }), [
    h("p", null, t("chan.text")),
    box,
    h("p", { class: "text-muted text-s" }, t("chan.installed", { version: v.installed_version, channel: channelName(v.installed_channel) })),
  ], [{ label: t("chan.apply"), value: "yes", kind: "primary", action: "channel-apply" }]);
  if (!ok)
    return;
  const picked = box.querySelector("input:checked");
  const channel = picked instanceof HTMLInputElement ? picked.value : v.following;
  try {
    const r = await api.setChannel(l.server_id, l.item_id, channel);
    if (r.outcome === "update") {
      await api.update(l.server_id, l.item_id);
      toast(t("chan.updating", { name: l.name, channel: channelName(channel), version: r.version }), "info", t("chan.updatingHint"));
    }
    else if (r.outcome === "reinstall") {
      const again = await dialog(t("chan.downTitle", { channel: channelName(channel) }), [
        h("p", null, t("chan.downText", { channel: channelName(channel), version: r.version, installed: v.installed_version })),
        h("p", null, t("chan.downKeep", { channel: channelName(channel) })),
      ], [{ label: t("chan.reinstall", { version: r.version }), value: "yes", kind: "primary", action: "channel-reinstall" }], { cancelLabel: t("chan.keep", { version: v.installed_version }), focusCancel: true });
      if (again) {
        await api.reinstallChannel(l.server_id, l.item_id);
        toast(t("chan.reinstalling", { name: l.name, version: r.version }), "info", t("chan.updatingHint"));
      }
      else
        toast(t("chan.kept", { channel: channelName(channel) }), "ok");
    }
    else
      toast(t("chan.current", { name: l.name, channel: channelName(channel) }), "ok");
  }
  catch (e) {
    fail(e);
  }
  refresh();
}
