// Keys: overview of the signing roles (where each key lives), rotation, publisher
// delegations, admin devices and pairing codes, the server's audit log, and the
// backup of the root keys to removable media.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { clock, date } from "../shared/format.js";
import { t, tOr } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { badge } from "../shared/tiles.js";
import { tip } from "../shared/tip.js";
import { busy, button, check, field, input, listInput, listValue, pageHead, read, select, tabIntro, tabs } from "../form.js";
import { folderInput, usbPlaceholder, withFolder } from "../folder.js";
import { refreshProject } from "../main.js";
import { copyText, dialog, fail, toast } from "../ui.js";

const ROLES = ["owner", "publisher", "support", "readonly"];

function unix(s) {
  const n = Date.parse(s ?? "");
  return Number.isFinite(n) ? Math.floor(n / 1000) : null;
}

export function keysPage(root, app, tab) {
  const content = h("div", { class: "keys" });
  root.append(pageHead(t("keys.title"), null),
    tabs([["keys", t("keys.tab.keys")], ["delegations", t("keys.tab.delegations")], ["devices", t("keys.tab.devices")], ["audit", t("keys.tab.audit")], ["backup", t("keys.tab.backup")]], tab, (next) => go({ page: "keys", tab: next })),
    content);

  async function keys() {
    const k = await api.keysOverview();
    content.append(h("h2", { class: "section-title tab-intro" }, t("keys.tab.keys"), tip(t("keys.safety")), h("span", { class: "section-meta" }, t("keys.intro", { v: k.root_version, until: date(unix(k.root_expires)) }))),
      h("table", { class: "table" },
        h("thead", null, h("tr", null, h("th", null, t("keys.role")), h("th", null, t("keys.keyId")), h("th", null, t("keys.where")), h("th", null, ""))),
        h("tbody", null, ...k.keys.map((r) => h("tr", null,
          h("td", null, h("strong", null, tOr(`keys.r.${r.role}`, r.role)), tOr(`keys.r.${r.role}.hint`, "") ? tip(tOr(`keys.r.${r.role}.hint`, "")) : null),
          h("td", { class: "mono text-s" }, r.key_id.slice(0, 16)),
          h("td", null, r.server ? badge(t("keys.onServer"), "warn") : r.local ? badge(t("keys.onComputer"), r.role === "root" ? "warn" : "ok") : badge(t("keys.offline"), "ok")),
          h("td", null, r.role === "root" || r.server ? null : button(t("keys.rotate"), `rotate-${r.role}`, async () => {
            const ok = await dialog(t("keys.rotateTitle", { role: tOr(`keys.r.${r.role}`, r.role) }), [h("p", null, t("keys.rotateText"))], [{ label: t("keys.rotate"), value: "yes", kind: "primary" }]);
            if (!ok)
              return;
            try {
              const v = await api.keyRotate(r.role);
              toast(t("keys.rotated", { v }), "ok", t("keys.rotatedHint"));
              await refreshProject();
              go({ page: "keys", tab: "keys" });
            }
            catch (e) {
              fail(e);
            }
          }, "quiet sm", "refresh")))))));
    content.append(await thisComputer());
  }

  /// Saved passphrase and "Open the last store on start" for this computer.
  async function thisComputer() {
    const s = app.state ?? {};
    const box = h("section", { class: "section", attrs: { id: "this-computer" } }, h("h2", { class: "section-title" }, t("keys.computer")));
    if (!s.keyring) {
      box.append(h("p", { class: "note note-info" }, svgIcon("info"), h("span", null, t(s.keyring_backend ? "welcome.keychainUnavailable" : "welcome.keychainMissing"))));
      return box;
    }
    const saved = await api.passphraseSaved();
    const state = h("p", { attrs: { "data-state": saved ? "saved" : "not-saved" } }, saved ? t(`keys.savedIn.${s.keyring_backend}`) : t("keys.notSaved"));
    const toggle = button(saved ? t("keys.forget") : t("keys.remember"), saved ? "passphrase-forget" : "passphrase-remember", () => busy(toggle, async () => {
      if (saved) {
        const ok = await dialog(t("keys.forgetTitle"), [h("p", null, t("keys.forgetText"))], [{ label: t("keys.forget"), value: "yes", kind: "primary" }]);
        if (!ok)
          return;
      }
      try {
        const now = await api.passphraseRemember(!saved);
        toast(now ? t("keys.remembered") : t("keys.forgotten"), "ok");
        app.state = await api.appState().catch(() => app.state);
        go({ page: "keys", tab: "keys" });
      }
      catch (e) {
        fail(e);
      }
    }), "", saved ? "trash" : "key");
    const auto = check("open_last", t("keys.openLast"), s.open_last !== false, t("keys.openLastHint"));
    auto.querySelector("input")?.addEventListener("change", (e) => {
      const on = /** @type {HTMLInputElement} */ (e.target).checked;
      api.setOpenLast(on).then(() => {
        if (app.state)
          app.state.open_last = on;
      }, fail);
    });
    box.append(state, h("div", { class: "form-actions" }, toggle), auto);
    return box;
  }

  async function delegations() {
    const k = await api.keysOverview();
    content.append(tabIntro(t("keys.tab.delegations"), t("keys.delIntro")));
    for (const d of k.delegations)
      content.append(h("div", { class: "release-row" }, h("strong", null, d.name), h("span", { class: "mono text-s" }, d.keys.map((x) => x.slice(0, 12)).join(", ")), h("span", { class: "text-s" }, d.items.join(", ")),
        button(t("keys.delRemove"), `delegation-remove-${d.name}`, async () => {
          await api.delegationRemove(d.name).then(() => go({ page: "keys", tab: "delegations" }), fail);
        }, "quiet sm", "trash")));
    if (!k.delegations.length)
      content.append(h("p", { class: "text-muted" }, t("keys.noDel")));
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("keys.delName"), input("del_name", "")),
      field(t("keys.delItems"), listInput("del_items", []), t("keys.delItemsHint")),
      field(t("keys.delKey"), input("del_key", "", { class: "input mono", placeholder: "ed25519:…" }), t("keys.delKeyHint"), true));
    const add = button(t("keys.delAdd"), "delegation-add", () => busy(add, async () => {
      const v = read(f);
      try {
        await api.delegationAdd(v.del_name, v.del_key, listValue(v.del_items));
        toast(t("keys.delAdded"), "ok", t("keys.rotatedHint"));
        go({ page: "keys", tab: "delegations" });
      }
      catch (e) {
        fail(e, f);
      }
    }), "primary", "plus");
    content.append(h("h2", { class: "section-title" }, t("keys.delNew")), f, h("div", { class: "form-actions" }, add));
  }

  async function devices() {
    const list = await api.adminKeys();
    const me = app.project.server?.key_id;
    content.append(tabIntro(t("keys.tab.devices"), t("keys.devIntro")),
      h("table", { class: "table" },
        h("thead", null, h("tr", null, h("th", null, t("keys.device")), h("th", null, t("keys.devRole")), h("th", null, t("keys.added")), h("th", null, ""))),
        h("tbody", null, ...list.map((k) => h("tr", null,
          h("td", null, h("strong", null, k.name), k.key_id === me ? h("span", null, " ", badge(t("keys.thisDevice"), "ok")) : null, h("div", { class: "mono text-xs text-muted" }, k.key_id.slice(0, 16))),
          h("td", null, t(`role.${k.role}`), k.items?.length ? h("div", { class: "text-xs" }, k.items.join(", ")) : null),
          h("td", { class: "text-s" }, date(unix(k.added))),
          h("td", null, k.key_id === me ? null : button(t("keys.devRemove"), `device-remove-${k.key_id.slice(0, 8)}`, async () => {
            const ok = await dialog(t("keys.devRemoveTitle", { name: k.name }), [h("p", null, t("keys.devRemoveText"))], [{ label: t("keys.devRemove"), value: "yes", kind: "danger" }], { tone: "danger", focusCancel: true });
            if (ok)
              await api.adminKeyRemove(k.key_id).then(() => go({ page: "keys", tab: "devices" }), fail);
          }, "quiet sm", "trash")))))));
    const out = h("div");
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("keys.devRole"), select("pair_role", ROLES.map((r) => [r, t(`role.${r}`)]), "publisher"), t("keys.roleHint")),
      field(t("keys.pairItems"), listInput("pair_items", []), t("keys.pairItemsHint")),
      field(t("keys.pairMinutes"), input("pair_minutes", "15", { type: "number", min: "1", max: "60", class: "input input-num" })));
    const make = button(t("keys.pairMake"), "pairing-create", () => busy(make, async () => {
      const v = read(f);
      try {
        const r = await api.pairingCode(v.pair_role, listValue(v.pair_items), Number(v.pair_minutes));
        clear(out);
        out.append(h("div", { class: "pair-code" }, h("span", { class: "mono" }, r.code), button(t("copy.copy"), "pairing-copy", () => copyText(r.code), "quiet sm", "copy")),
          h("p", { class: "text-s text-muted" }, t("keys.pairValid", { time: clock(unix(r.expires)) })));
      }
      catch (e) {
        fail(e, f);
      }
    }), "primary", "plus");
    content.append(h("h2", { class: "section-title" }, t("keys.pairTitle")), f, h("div", { class: "form-actions" }, make), out);
  }

  async function audit() {
    const a = await api.auditLog();
    content.append(a.intact
      ? h("div", { class: "note note-ok" }, svgIcon("check"), h("span", null, t("keys.auditOk", { n: a.entries.length })))
      : h("div", { class: "note note-danger" }, svgIcon("warning"), h("span", null, t("keys.auditBroken"), h("span", { class: "mono text-xs line-block" }, a.problem ?? ""))));
    content.append(h("table", { class: "table table-compact" },
      h("thead", null, h("tr", null, h("th", { class: "num" }, "#"), h("th", null, t("keys.auTime")), h("th", null, t("keys.auWho")), h("th", null, t("keys.auAction")), h("th", null, t("keys.auTarget")), h("th", null, t("keys.auResult")))),
      h("tbody", null, ...a.entries.slice().reverse().slice(0, 300).map((e) => h("tr", null,
        h("td", { class: "num mono" }, String(e.seq)),
        h("td", { class: "text-s nowrap" }, `${date(unix(e.time))}, ${clock(unix(e.time))}`),
        h("td", { class: "mono text-xs nowrap" }, `${e.key_id.slice(0, 8)} ${e.role}`),
        h("td", null, e.action), h("td", { class: "mono text-xs", title: e.target }, e.target.length > 56 ? `${e.target.slice(0, 40)}…${e.target.slice(-12)}` : e.target),
        h("td", null, badge(tOr(`keys.res.${e.result}`, e.result), e.result === "ok" ? "ok" : "danger")))))));
  }

  async function backup() {
    const p = app.project;
    content.append(tabIntro(t("keys.tab.backup"), t("keys.backupIntro")),
      h("ol", { class: "steps" }, h("li", null, t("keys.backup1")), h("li", null, t("keys.backup2")), h("li", null, t("keys.backup3"))),
      h("p", null, p.root_keys_local ? t("keys.rootLocal", { n: p.root_keys_local, total: p.root_keys_total, k: p.root_threshold }) : t("keys.rootOffline")));
    const f = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("keys.backupTarget"), folderInput("backup_target", "", { placeholder: usbPlaceholder() }), t("keys.backupTargetHint"), true),
      check("backup_remove", t("keys.backupRemove"), false, t("keys.backupRemoveHint")));
    const go1 = button(t("keys.backupRun"), "root-backup", () => busy(go1, async () => {
      const v = read(f);
      try {
        const r = await withFolder((create) => api.rootBackup(v.backup_target, !!v.backup_remove, create));
        if (!r)
          return;
        toast(t("keys.backupDone", { n: r.copied.length }), "ok", r.removed ? t("keys.backupRemoved") : t("keys.backupKept"));
        await refreshProject();
      }
      catch (e) {
        fail(e, f);
      }
    }), "primary", "key");
    const rf = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
      field(t("keys.restoreSource"), folderInput("restore_source", "", { placeholder: usbPlaceholder() }), t("keys.restoreHint"), true));
    const go2 = button(t("keys.restoreRun"), "root-restore", () => busy(go2, async () => {
      try {
        const n = await api.rootRestore(read(rf).restore_source);
        if (n === 0) {
          toast(t("keys.restoredNone"), "info", t("keys.restoredNoneHint"));
          return;
        }
        toast(t("keys.restored", { n }), "ok", t("keys.restoredHint"));
        await refreshProject();
      }
      catch (e) {
        fail(e, rf);
      }
    }), "", "undo");
    content.append(p.root_keys_local ? h("div", null, f, h("div", { class: "form-actions" }, go1)) : null,
      h("h2", { class: "section-title" }, t("keys.restoreTitle")), rf, h("div", { class: "form-actions" }, go2));
  }

  const panels = { keys, delegations, devices, audit, backup };
  (panels[tab] ?? keys)().catch(fail);
}
