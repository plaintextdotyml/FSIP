// Releases of an item: one version as a platform matrix. Each row is one target
// (Windows x64, macOS universal, …) with its own drop area and “Choose file…” or
// “Choose folder…”. Several builds dropped at once are recognised and sorted into
// their rows. Changelog, channel and update policy are entered once per version.
// A version can be published for some platforms first and get the others later, as
// long as it is the newest version (same release, same seq).
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t, tn, tOr } from "../shared/i18n/index.js";
import { bytes, list as listText } from "../shared/format.js";
import { dialog } from "../shared/feedback.js";
import { attention, busy, button, check, dropTarget, field, input, listValue, read, select, textarea } from "../form.js";
import { justClosedBy, openMenu } from "../shared/menu.js";
import { tip } from "../shared/tip.js";
import { explain } from "../errors.js";
import { fail, toast } from "../ui.js";

/** Rows of the matrix: [os, arch, available]. */
export const TARGETS = [
  ["windows", "x64", true], ["windows", "arm64", true],
  ["macos", "universal", true], ["macos", "arm64", true], ["macos", "x64", true],
  ["linux", "x64", true], ["linux", "arm64", true],
  ["android", "arm64", false],
  ["any", "any", true],
];

const key = (os, arch) => `${os}/${arch}`;

function targetName(os, arch) {
  return os === "any" ? t("rel.p.any") : t("rel.target", { os: t(`rel.p.${os}`), arch: tOr(`rel.a.${arch}`, arch) });
}

/** Row for a detected build: exact target, else same system (macOS universal first). */
function rowFor(b, rows) {
  if (rows.has(key(b.os, b.arch)))
    return key(b.os, b.arch);
  const same = TARGETS.find(([os, , ok]) => ok && os === b.os);
  return same ? key(same[0], same[1]) : key("any", "any");
}

function badge(text, tone) {
  return h("span", { class: `badge badge-${tone}` }, text);
}

/** The release panel of an item. */
/** ID from a name: lower case, digits and dashes (`HD textures` → `hd-textures`). */
function slugId(name) {
  return name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 32).replace(/^[^a-z]+/, "");
}

/** One component: name, files, selected in one row; ID, languages, needs and group
 *  behind “Details”. */
function componentEditor(c, i, onRemove) {
  const name = input(`label_${i}`, c.label, { placeholder: t("comp.labelPh") });
  const id = input(`id_${i}`, c.id, { class: "input mono", placeholder: "hd" });
  name.addEventListener("input", () => {
    if (!c.id)
      id.value = slugId(name.value);
  });
  const remove = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("comp.remove"), ariaLabel: t("comp.remove"), attrs: { "data-action": `comp-remove-${i}` }, onClick: onRemove }, svgIcon("trash"));
  return h("div", { class: "comp-edit", attrs: { "data-comp": String(i) } },
    h("div", { class: "comp-edit-row" },
      field(t("comp.label"), name),
      field(t("comp.paths"), input(`paths_${i}`, (c.paths ?? []).join(", "), { class: "input mono", placeholder: "data/hd/**" }), t("comp.pathsHint")),
      field(t("comp.default"), select(`default_${i}`, [["off", t("comp.def.off")], ["on", t("comp.def.on")], ["language", t("comp.def.language")]], c.default || "off")),
      remove),
    h("details", { class: "comp-more" }, h("summary", null, t("comp.details")),
      h("div", { class: "form-grid" },
        field(t("comp.id"), id, t("comp.idHint")),
        field(t("comp.languages"), input(`languages_${i}`, (c.languages ?? []).join(", "), { placeholder: "de, en" })),
        field(t("comp.needs"), input(`requires_${i}`, (c.requires ?? []).join(", "), { class: "input mono" }), t("comp.needsHint")),
        field(t("comp.group"), input(`group_${i}`, c.group ?? "", { class: "input mono" })))));
}

/// Releases → “Components…” (change 2027-01-J1): rules from folders and patterns,
/// stored as components.toml (same IDs on every platform), with the sizes of the
/// newest packed release. They apply from the next release.
async function componentsDialog(item) {
  let form;
  try {
    form = await api.componentsGet(item);
  }
  catch (e) {
    fail(e);
    return;
  }
  const list = h("div", { class: "comp-edits" });
  const preview = h("div", { class: "comp-preview" });
  const sync = () => {
    const v = read(list);
    form.components = form.components.map((_, i) => ({
      id: (v[`id_${i}`] ?? "").trim() || slugId(v[`label_${i}`] ?? ""), label: v[`label_${i}`] ?? "", default: v[`default_${i}`] ?? "off",
      languages: listValue(v[`languages_${i}`]), paths: listValue(v[`paths_${i}`]),
      requires: listValue(v[`requires_${i}`]), group: (v[`group_${i}`] ?? "").trim(), hidden: false,
    }));
  };
  const paint = () => {
    clear(list);
    form.components.forEach((c, i) => list.appendChild(componentEditor(c, i, () => {
      sync();
      form.components.splice(i, 1);
      paint();
    })));
    clear(preview);
    if (form.preview.length)
      preview.append(
        h("h3", { class: "comp-preview-title" }, t("comp.preview", { of: form.preview_of ?? "" })),
        h("dl", { class: "kv" }, ...form.preview.flatMap((r) => [h("dt", null, r.id === "base" ? t("comp.base") : (form.components.find((c) => c.id === r.id)?.label || r.id)), h("dd", { class: "num" }, tn("comp.files", r.files, { size: bytes(r.size) }))])));
    if (form.unmatched.length)
      preview.appendChild(h("ul", { class: "attn-list" }, attention("warn", "warning", t("comp.unmatched", { list: listText(form.unmatched.map((u) => form.components.find((c) => c.id === u)?.label || u)) }))));
  };
  const add = button(t("comp.add"), "comp-add", () => {
    sync();
    form.components.push({ id: "", label: "", default: "off", languages: [], paths: [], requires: [], group: "", hidden: false });
    paint();
  }, "sm", "plus");
  paint();
  const ok = await dialog(t("comp.title"), [h("p", { class: "text-s text-muted" }, t("comp.lead"), " ", tip(t("comp.rule"))), list, h("div", { class: "comp-add" }, add), preview], [{ label: t("comp.save"), value: "save", kind: "primary", action: "comp-save" }], { cls: "dialog-wide" });
  if (!ok)
    return;
  sync();
  try {
    const saved = await api.componentsSet({ item, components: form.components, groups: form.groups, launch: form.launch });
    toast(t("comp.saved"), "ok", saved.unmatched.length ? t("comp.unmatched", { list: listText(saved.unmatched) }) : t("comp.savedHint"));
  }
  catch (e) {
    fail(e);
  }
}

export function platformReleases(content, id) {
  const rows = new Map(TARGETS.map(([os, arch, ok]) => [key(os, arch), { os, arch, ok, shown: false, build: null, error: null, result: null, existing: false, launch: "", shortcut: true, min_os: "" }]));
  let list = [];
  const versionIn = input("version", "", { placeholder: "1.0.0" });
  const channelIn = select("channel", ["stable", "beta", "alpha", "dev"].map((c) => [c, t(`rel.ch.${c}`)]), "stable");
  const paintChannelHint = () => {
    channelIn.title = t(channelIn.value === "stable" ? "rel.chHint.stable" : "rel.chHint.test", { channel: t(`rel.ch.${channelIn.value}`) });
  };
  channelIn.addEventListener("change", paintChannelHint);
  paintChannelHint();
  const policyIn = select("update_policy", ["optional", "recommended", "required", "security"].map((p) => [p, t(`rel.policy.${p}`)]), "optional");
  const changelogIn = textarea("changelog", "", 2);
  const versionNote = h("div", { class: "version-note" });
  const matrix = h("div", { class: "matrix", role: "table", ariaLabel: t("rel.matrix") });
  const summary = h("div", { class: "matrix-summary" });
  const listBox = h("div", { class: "release-list" });

  function newest() {
    return list.find((r) => !r.revoked) ?? null;
  }

  /** Marks targets that the typed version already has (adding to the newest). */
  function syncExisting() {
    const v = versionIn.value.trim();
    const n = newest();
    const same = n && n.version === v && n.channel === channelIn.value;
    for (const r of rows.values())
      r.existing = !!(same && n.targets.includes(key(r.os, r.arch)));
    clear(versionNote);
    const older = list.slice(1).find((r) => r.version === v && !r.revoked);
    if (older)
      versionNote.append(h("div", { class: "note note-danger" }, svgIcon("warning"), h("span", null, t("rel.olderVersion", { version: v }))));
    else if (same)
      versionNote.append(h("div", { class: "note note-info" }, svgIcon("info"), h("span", null, t("rel.addingTo", { version: v, n: n.targets.length }))));
    paintRows();
  }
  versionIn.addEventListener("input", syncExisting);
  channelIn.addEventListener("change", syncExisting);

  async function assign(paths, target) {
    let found;
    try {
      found = await api.scanBuilds(paths);
    }
    catch (e) {
      fail(e);
      return;
    }
    found.forEach((f, i) => {
      if (f.error) {
        const r = rows.get(target ?? key("any", "any"));
        if (target && r) {
          r.build = null;
          r.error = f.error;
        }
        else
          fail(f.error);
        return;
      }
      const b = f.ok;
      const k = target && i === 0 ? target : rowFor(b, rows);
      const r = rows.get(k);
      if (!r || !r.ok)
        return;
      r.build = b;
      r.error = null;
      r.result = null;
      r.launch = b.launch[0] ?? "";
      r.mismatch = target && i === 0 && (b.os !== r.os || (b.arch !== r.arch && b.arch !== "any")) ? targetName(b.os, b.arch) : "";
    });
    paintRows();
  }

  function rowStatus(r) {
    if (r.result?.packed) {
      const p = r.result.packed;
      const out = [badge(t("rel.st.packed"), "ok"), h("span", { class: "text-s" }, t("rel.packedRow", { newc: p.new_chunks, size: bytes(p.new_bytes), reused: p.reused_chunks }))];
      // Same share with several platforms: one sentence.
      const by = new Map();
      for (const s of r.result.shares ?? [])
        by.set(s.percent, [...(by.get(s.percent) ?? []), targetName(s.os, s.arch)]);
      for (const [percent, names] of [...by].sort((a, b) => b[0] - a[0]))
        out.push(h("span", { class: "text-s text-muted share" }, t("rel.shares", { percent, other: listText(names) })));
      return out;
    }
    if (r.result?.error || r.error) {
      const x = explain(r.result?.error ?? r.error);
      return [badge(t("rel.st.error"), "danger"), h("span", { class: "text-s" }, x.title, " ", h("span", { class: "text-muted" }, x.fix))];
    }
    if (r.existing)
      return [badge(t("rel.st.inRelease"), "info"), h("span", { class: "text-s text-muted" }, t("rel.inRelease"))];
    if (r.build) {
      const b = r.build;
      const out = [badge(t("rel.st.detected"), "plain"), h("span", { class: "text-s" }, h("span", { class: "mono" }, b.name), " ", h("span", { class: "text-muted" }, t("rel.scanned", { files: b.files, size: bytes(b.bytes) })))];
      if (b.unpacked)
        out.push(h("span", { class: "text-xs text-muted" }, t("rel.unpacked")));
      if (r.mismatch)
        out.push(h("span", { class: "text-xs text-warn" }, t("rel.mismatch", { found: r.mismatch })));
      if (b.warning)
        out.push(h("span", { class: "text-xs text-warn" }, t(`rel.warn.${b.warning}`)));
      return out;
    }
    return [h("span", { class: "text-s text-muted" }, t("rel.st.empty"))];
  }

  function rowEl(r) {
    const k = key(r.os, r.arch);
    const pick = (folder) => async () => {
      const paths = await api.pickPaths(folder).catch(() => []);
      if (paths.length)
        assign(paths.slice(0, 1), k);
    };
    const extra = [];
    if (r.build && !r.result?.packed && !r.existing && r.os !== "any") {
      const launch = select(`launch-${k}`, [["", t("rel.noLaunch")], ...r.build.launch.map((l) => [l, l])], r.launch);
      launch.addEventListener("change", () => { r.launch = launch.value; });
      const sc = check(`shortcut-${k}`, t("rel.shortcutShort"), r.shortcut);
      sc.querySelector("input")?.addEventListener("change", (e) => { r.shortcut = !!e.target?.checked; });
      const minOs = input(`min_os-${k}`, r.min_os, { placeholder: t(`rel.minOsPh.${r.os}`) });
      minOs.addEventListener("input", () => { r.min_os = minOs.value; });
      extra.push(h("div", { class: "matrix-extra" },
        field(t("rel.launch"), launch), field(t("rel.minOs"), minOs), sc));
    }
    const clearBtn = r.build && !r.result?.packed ? button(t("rel.clear"), `clear-${k}`, () => { r.build = null; r.error = null; r.mismatch = ""; paintRows(); }, "quiet sm") : null;
    const el = h("div", { class: `matrix-row${r.ok ? "" : " is-disabled"}${r.build ? " has-build" : ""}${r.result?.packed ? " is-packed" : ""}`, role: "row", attrs: { "data-target": k } },
      h("div", { class: "matrix-target", role: "rowheader" }, h("strong", null, targetName(r.os, r.arch))),
      h("div", { class: "matrix-status", role: "cell" }, ...rowStatus(r)),
      h("div", { class: "matrix-actions", role: "cell" },
        r.ok && !r.existing && !r.result?.packed && !r.build ? button(t("drop.chooseFile"), `file-${k}`, pick(false), "sm") : null,
        r.ok && !r.existing && !r.result?.packed && !r.build ? button(t("drop.chooseFolder"), `folder-${k}`, pick(true), "sm") : null,
        clearBtn,
        !r.build && !r.existing && !r.result?.packed ? h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("rel.hideRow"), ariaLabel: t("rel.hideRow"), onClick: () => { r.shown = false; r.error = null; paintRows(); } }, svgIcon("close")) : null),
      ...extra);
    if (r.ok && !r.existing)
      dropTarget(el, (paths) => assign(paths.slice(0, 1), k));
    return el;
  }

  /// Rows with something in them; the others wait behind “Add platform”.
  const visible = (r) => r.shown || r.build || r.error || r.result || r.existing;

  function addRow() {
    const hidden = [...rows.values()].filter((r) => r.ok && !visible(r));
    const add = h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "release-add-platform", "aria-haspopup": "menu", "aria-expanded": "false" } }, svgIcon("plus"), t("rel.addPlatformRow"));
    add.disabled = !hidden.length;
    add.addEventListener("click", () => {
      if (justClosedBy(add))
        return;
      openMenu({ label: t("rel.addPlatformRow"), anchor: add, items: hidden.map((r) => ({ label: targetName(r.os, r.arch), onSelect: () => {
        r.shown = true;
        paintRows();
        matrix.querySelector(`[data-target="${CSS.escape(key(r.os, r.arch))}"] button`)?.focus();
      } })) });
    });
    return h("div", { class: "matrix-row matrix-drop", role: "row" },
      h("div", { class: "matrix-target", role: "cell" }, add),
      h("div", { class: "matrix-status", role: "cell" }, h("span", { class: "text-s text-muted" }, t("rel.dropMany"))));
  }

  function paintRows() {
    clear(matrix);
    for (const r of rows.values())
      if (visible(r))
        matrix.append(rowEl(r));
    matrix.append(addRow());
    const ready = [...rows.values()].filter((r) => r.build && !r.result?.packed && !r.existing);
    pack.disabled = !ready.length;
    clear(summary);
    summary.append(h("span", { class: "text-s text-muted" }, ready.length ? t("rel.readyCount", { n: ready.length }) : ""));
  }

  const pack = button(t("rel.pack"), "release-pack", async () => {
    const v = versionIn.value.trim();
    if (!v) {
      versionIn.focus();
      toast(t("rel.needVersion"), "error");
      return;
    }
    const ready = [...rows.values()].filter((r) => r.build && !r.result?.packed && !r.existing);
    await busy(pack, async () => {
      clear(summary);
      summary.append(h("p", { class: "text-muted" }, svgIcon("refresh", "ico spin"), t("rel.packing")));
      try {
        const res = await api.releasePack({
          item: id, version: v, channel: channelIn.value, update_policy: policyIn.value, changelog: changelogIn.value,
          rows: ready.map((r) => ({ os: r.os, arch: r.arch, path: r.build.path, launch: r.launch, shortcut: r.shortcut && !!r.launch, min_os: r.min_os })),
        });
        for (const x of res) {
          const r = rows.get(key(x.os, x.arch));
          if (r)
            r.result = x;
        }
        const ok = res.filter((x) => x.packed).length;
        if (ok)
          toast(t("rel.packedToast", { version: v, n: ok }), "ok", t("rel.packedToastHint"));
        await loadList(false);
      }
      catch (e) {
        fail(e);
      }
      paintRows();
    });
  }, "primary");

  // Several builds at once: anywhere on the panel outside a row.
  const panel = h("section", { class: "section release-matrix" },
    h("h2", { class: "section-title" }, t("rel.new"), tip(t("rel.matrixSub"))),
    h("div", { class: "version-fields" },
      field(t("rel.version"), versionIn, t("rel.versionHint")),
      field(t("rel.channel"), channelIn),
      field(t("rel.policy"), policyIn)),
    versionNote,
    matrix,
    h("div", { class: "changelog-field" }, field(t("rel.changelog"), changelogIn, t("rel.changelogHint"), true)),
    h("div", { class: "form-actions" }, summary, pack));
  dropTarget(panel, (paths) => assign(paths));

  async function loadList(resetVersion = true) {
    try {
      list = await api.releases(id);
    }
    catch (e) {
      fail(e);
      list = [];
    }
    clear(listBox);
    if (!list.length)
      listBox.append(h("p", { class: "text-muted" }, t("rel.none")));
    list.forEach((r, i) => {
      const addLater = i === 0 && !r.revoked
        ? button(t("rel.addPlatform"), `release-add-${r.seq}`, () => {
          versionIn.value = r.version;
          channelIn.value = r.channel;
          for (const row of rows.values())
            row.result = null;
          syncExisting();
          panel.scrollIntoView({ block: "start" });
        }, "sm", "plus")
        : null;
      const STATE = { published: ["rel.state.published", "ok"], uploaded: ["rel.state.uploaded", "info"], local: ["rel.state.local", "muted"] };
      const [stateKey, stateTone] = STATE[r.state] ?? STATE.local;
      const stateBadge = badge(t(stateKey), stateTone);
      stateBadge.title = t(`${stateKey}Hint`);
      const upload = r.state === "local" && !r.revoked && r.local_build
        ? button(t("rel.uploadNow"), `release-upload-${r.seq}`, () => busy(upload, async () => {
          try {
            const o = await api.releaseUpload(id, r.seq);
            toast(t("rel.uploaded", { version: r.version }), "ok", t("rel.uploadedHint", { n: o.uploaded, size: bytes(o.bytes) }));
            loadList(false);
          }
          catch (e) {
            fail(e);
          }
        }), "sm")
        : null;
      const revoke = async () => {
        const ok = await dialog(t("rel.revokeTitle", { version: r.version }), [h("p", null, t("rel.revokeText"))], [{ label: t("rel.revoke"), value: "yes", kind: "danger" }], { tone: "danger", focusCancel: true });
        if (ok)
          await api.releaseRevoke(id, r.seq).then(() => loadList(false), fail);
      };
      const more = h("button", { class: "btn btn-quiet btn-sm btn-icon", title: t("rel.more"), ariaLabel: t("rel.moreFor", { version: r.version }), attrs: { "aria-haspopup": "menu", "aria-expanded": "false", "data-action": `release-more-${r.seq}` } }, svgIcon("more"));
      more.addEventListener("click", () => {
        if (justClosedBy(more))
          return;
        openMenu({ label: t("rel.moreFor", { version: r.version }), anchor: more, items: [
          ...(addLater ? [{ label: t("rel.addPlatform"), icon: "plus", onSelect: () => addLater.click() }] : []),
          { label: t("rel.revokeDots"), icon: "trash", danger: true, onSelect: revoke },
        ] });
      });
      if (addLater)
        addLater.hidden = true;
      const targets = r.targets.map((x) => { const [os, arch] = x.split("/"); return targetName(os, arch); });
      listBox.append(h("div", { class: `release-row${r.revoked ? " is-revoked" : ""}` },
        h("span", { class: "release-version" }, h("strong", null, r.version), r.channel !== "stable" ? badge(tOr(`rel.ch.${r.channel}`, r.channel), "info") : null),
        h("span", { class: "release-targets text-s text-muted", title: `seq ${r.seq}` }, listText(targets),
          r.components.length ? h("span", { class: "release-comps" }, t("rel.withComponents", { list: listText(r.components) })) : null),
        h("span", { class: "release-state" }, r.revoked ? badge(t("rel.revoked"), "danger") : stateBadge,
          r.policy === "optional" ? null : badge(t(`rel.policy.${r.policy}`), "warn"),
          r.local_build ? null : h("span", { class: "text-xs text-muted", title: t("rel.noLocalBuild") }, svgIcon("cloud-off"))),
        h("span", { class: "row-actions" }, r.revoked ? null : upload, addLater, r.revoked ? null : more)));
    });
    if (resetVersion && !versionIn.value)
      versionIn.value = "";
    syncExisting();
  }

  const audience = h("details", { class: "audience" },
    h("summary", null, t("rel.who")),
    h("dl", { class: "kv" },
      h("dt", null, t("rel.who.public")), h("dd", null, t("rel.who.publicText")),
      h("dt", null, t("rel.who.channel")), h("dd", null, t("rel.who.channelText")),
      h("dt", null, t("rel.who.upload")), h("dd", null, t("rel.who.uploadText")),
      h("dt", null, t("rel.who.realm"), " ", badge(t("rel.comingLater"), "muted")), h("dd", null, t("rel.who.realmText"))));
  const compsBtn = button(t("comp.open"), "components", () => componentsDialog(id), "sm");
  content.append(h("section", { class: "section" }, h("div", { class: "section-head" }, h("h2", { class: "section-title" }, t("rel.list")), compsBtn), listBox, audience), panel);
  paintRows();
  loadList();
}
