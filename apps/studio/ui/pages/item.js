// Item editor: product page, images, age rating, access and markets, releases,
// and a live preview that uses the client's own product page.
import { api } from "../api.js";
import { clear, h, setAccent, setImage, svgIcon } from "../shared/dom.js";
import { bytes } from "../shared/format.js";
import { t, tOr } from "../shared/i18n/index.js";
import { inline } from "../shared/markdown.js";
import { go } from "../shared/nav.js";
import { productView } from "../shared/product-view.js";
import { badge } from "../shared/tiles.js";
import { tip } from "../shared/tip.js";
import { actionButton } from "../shared/action.js";
import { platformReleases } from "./releases.js";
import { postsPanel } from "./posts.js";
import { itemSectionsPanel } from "./pages.js";
import { attention, busy, button, check, dropZone, field, input, listInput, listValue, read, select, tabs, textarea } from "../form.js";
import { fail, toast } from "../ui.js";

const KINDS = ["app", "document", "package", "media", "course", "link", "collection", "feed"];
const BELONGS = ["", "addon", "extra"];
const ACCESS = ["free", "login", "entitlement", "purchase"];
const SYSTEMS = ["x-self", "USK", "PEGI", "ESRB", "IARC", "FSK"];
const RATING_TYPES = ["min_age", "exempt", "adult_only", "pending", "unrated"];
const SOURCES = ["self", "authority", "iarc"];
const COUNTRIES = ["DE", "AT", "CH", "FR", "NL", "GB", "US"];

function blankForm() {
  return { id: "", new: true, kind: "app", name: "", summary: "", description: "", publisher: "", developer: "", categories: [], tags: [], access: "free", external_purchase_url: "", markets: [], price: "", currency: "EUR", icon: null, icon_path: null, media: [], ratings: [], belongs_to: "", belongs_to_item: "", target_dir: "", related: [], contains: [], addons: [] };
}

/// Markdown preview with the client's inline rules (headings, lists, paragraphs).
export function mdPreview(text) {
  const out = h("div", { class: "prose md-preview" });
  for (const block of String(text ?? "").split(/\n\s*\n/)) {
    const lines = block.trim().split("\n");
    if (!lines[0])
      continue;
    if (/^#{1,3} /.test(lines[0]))
      out.appendChild(h("h3", null, ...inline(lines[0].replace(/^#+ /, ""))));
    else if (lines.every((l) => /^[-*] /.test(l)))
      out.appendChild(h("ul", null, ...lines.map((l) => h("li", null, ...inline(l.slice(2))))));
    else if (lines.every((l) => /^\d+\. /.test(l)))
      out.appendChild(h("ol", null, ...lines.map((l) => h("li", null, ...inline(l.replace(/^\d+\. /, ""))))));
    else if (lines[0].startsWith("> "))
      out.appendChild(h("div", { class: "note note-info" }, svgIcon("info"), h("span", null, ...inline(lines.map((l) => l.replace(/^> ?/, "")).join(" ")))));
    else
      out.appendChild(h("p", null, ...inline(lines.join(" "))));
  }
  return out;
}

function thumb(hashOrUrl, isUrl = false) {
  const img = h("img", { class: "thumb-img" });
  if (isUrl)
    setImage(img, hashOrUrl, "");
  else if (hashOrUrl)
    api.asset(hashOrUrl).then((u) => setImage(img, u, ""), () => undefined);
  return img;
}

function problemText(p) {
  return p ? tOr(`img.${p}`, p) : "";
}

export function itemPage(root, id, tab) {
  let form = blankForm();
  const head = h("div");
  const content = h("div", { class: "item-content" });
  root.append(head, content);
  const save = button(t("item.save"), "item-save", () => doSave(), "primary");

  const syncTab = () => {
    const v = read(content);
    if (tab === "page") {
      Object.assign(form, {
        name: v.name ?? form.name, summary: v.summary ?? form.summary, description: v.description ?? form.description,
        kind: v.kind ?? form.kind, publisher: v.publisher ?? form.publisher, developer: v.developer ?? form.developer,
        categories: listValue(v.categories), tags: listValue(v.tags),
        belongs_to: v.belongs_to ?? form.belongs_to, belongs_to_item: v.belongs_to_item ?? form.belongs_to_item,
        target_dir: v.target_dir ?? form.target_dir, related: v.related === undefined ? form.related : listValue(v.related),
        contains: v.contains === undefined ? form.contains : listValue(v.contains),
      });
      if (form.new && v.id !== undefined)
        form.id = v.id.trim();
    }
    if (tab === "access") {
      Object.assign(form, { access: v.access, price: v.price, currency: v.currency, external_purchase_url: v.external_purchase_url, markets: v.markets_all ? [] : listValue(v.markets) });
    }
    if (tab === "media")
      content.querySelectorAll("[data-media]").forEach((el) => {
        const i = Number(el.getAttribute("data-media"));
        const alt = el.querySelector("input");
        if (form.media[i] && alt instanceof HTMLInputElement)
          form.media[i].alt = alt.value;
      });
    if (tab === "age")
      form.ratings = [...content.querySelectorAll("[data-rating]")].map((el, i) => {
        const r = read(el);
        const prev = form.ratings[i] ?? {};
        const badgeAlt = r[`badge_alt_${i}`] ?? "";
        return {
          system: r[`system_${i}`], regions: listValue(r[`regions_${i}`]), kind: r[`kind_${i}`], value: r[`value_${i}`],
          min_age: r[`min_age_${i}`] === "" ? null : Number(r[`min_age_${i}`]), source: r[`source_${i}`], certificate: r[`certificate_${i}`] ?? "",
          descriptors: listValue(r[`descriptors_${i}`]), interactive: listValue(r[`interactive_${i}`]), label: r[`label_${i}`],
          badge: prev.badge ? { ...prev.badge, alt: badgeAlt } : null,
        };
      });
  };

  async function doSave() {
    syncTab();
    await busy(save, async () => {
      try {
        form = await api.itemSave(form);
        toast(t("item.saved", { name: form.name }), "ok");
        if (id !== form.id) {
          id = form.id;
          go({ page: "item", id, tab });
          return;
        }
        paint();
      }
      catch (e) {
        fail(e, content);
      }
    });
  }

  function paintHead() {
    clear(head);
    const tablist = tabs([
      ["page", t("item.tab.page")], ["sections", t("item.tab.sections")], ["media", t("item.tab.media")], ["age", t("item.tab.age")],
      ["access", t("item.tab.access")], ["releases", t("item.tab.releases")],
      ...(form.kind === "feed" ? [["posts", t("item.tab.posts")]] : []), ["preview", t("item.tab.preview")],
    ], tab, (next) => {
      if (!id && ["releases", "preview", "posts", "sections"].includes(next)) {
        toast(t("item.saveFirst"), "info", t("item.saveFirst.hint"));
        return;
      }
      syncTab();
      tab = next;
      paint();
    });
    head.append(
      h("div", { class: "page-tools" }, h("button", { class: "btn btn-quiet back", attrs: { "data-action": "items-back" }, onClick: () => go({ page: "items" }) }, svgIcon("back"), t("nav.items"))),
      h("header", { class: "page-head" },
        h("div", { class: "page-title" }, h("h1", null, form.name || t("item.newTitle")), h("p", { class: "page-sub mono" }, form.new ? t("item.newSub") : form.id)),
        h("div", { class: "page-actions" }, save)),
      missingNote(),
      tablist);
  }

  /// Not blocking: one line each for a missing icon or age rating, with the way there.
  function missingNote() {
    const noIcon = !form.icon && !form.icon_path;
    const noAge = !form.ratings.length;
    if (!noIcon && !noAge)
      return null;
    const link = (key, to) => button(t(key), `go-${to}`, () => {
      syncTab();
      tab = to;
      paint();
    }, "quiet sm");
    const what = [noIcon ? t("item.missIcon") : null, noAge ? t("item.missAge") : null].filter(Boolean);
    return h("ul", { class: "attn-list item-missing", attrs: { role: "note", "aria-label": t("item.missTitle") } },
      attention("warn", "info", what.join(t("item.missSep")), h("span", { class: "actions" }, noIcon ? link("item.missIconGo", "media") : null, noAge ? link("item.missAgeGo", "age") : null),
        [noIcon ? t("item.missIconTip") : "", noAge ? t("item.missAgeTip") : ""].filter(Boolean).join(" ")));
  }

  function paint() {
    paintHead();
    clear(content);
    content.closest(".page")?.classList.toggle("page-wide", tab === "sections");
    switch (tab) {
      case "page": pagePanel(); break;
      case "media": mediaPanel(); break;
      case "age": agePanel(); break;
      case "access": accessPanel(); break;
      case "releases": releasesPanel(); break;
      case "preview": previewPanel(); break;
      case "posts": postsPanel(content, id).catch(fail); break;
      case "sections": itemSectionsPanel(content, id); break;
    }
  }

  function pagePanel() {
    const desc = textarea("description", form.description, 14);
    const prev = h("div", { class: "md-side" }, mdPreview(form.description));
    desc.addEventListener("input", () => {
      clear(prev);
      prev.appendChild(mdPreview(desc.value));
    });
    const nameInput = input("name", form.name);
    content.append(h("div", { class: "form-grid" },
      field(t("item.name"), nameInput),
      form.new ? idField(nameInput) : null,
      field(t("item.kind"), select("kind", KINDS.map((k) => [k, tOr(`kind.${k}`, k)]), form.kind)),
      field(t("item.summary"), input("summary", form.summary, { maxLength: 200 }), t("item.summaryHint"), true),
      field(t("item.publisher"), input("publisher", form.publisher)),
      field(t("item.developer"), input("developer", form.developer)),
      field(t("item.categories"), listInput("categories", form.categories), t("item.listHint")),
      field(t("item.tags"), listInput("tags", form.tags), t("item.listHint"))),
    h("div", { class: "md-editor" }, field(t("item.description"), desc, t("item.descriptionHint")), h("div", null, h("span", { class: "field-label" }, t("item.descPreview")), prev)),
    relationsSection());
  }

  /// “Belongs to” (change 2027-01-J1): nothing, add-on for … (installs into the base's
  /// folder, Studio lists it at the base) or extra for … (usable alone). The rule of
  /// thumb sits in the (i). Related items and, for collections, the contained items.
  function relationsSection() {
    const others = h("select", { class: "input select", name: "belongs_to_item" }, h("option", { value: "" }, t("item.rel.pick")));
    const kindSel = select("belongs_to", BELONGS.map((k) => [k, t(`item.rel.${k || "none"}`)]), form.belongs_to);
    const dir = input("target_dir", form.target_dir, { placeholder: form.id || "dlc/level-pack", class: "input mono" });
    const dirField = field(t("item.rel.folder"), dir, t("item.rel.folderHint"));
    const forField = field(t("item.rel.for"), others);
    const paintKind = () => {
      forField.hidden = !kindSel.value;
      dirField.hidden = kindSel.value !== "addon";
    };
    kindSel.addEventListener("change", paintKind);
    paintKind();
    api.items().then((rows) => {
      for (const r of rows.filter((x) => x.id !== form.id))
        others.appendChild(h("option", { value: r.id }, r.name));
      others.value = form.belongs_to_item ?? "";
    }, () => undefined);
    return h("section", { class: "section item-rel" },
      h("h2", { class: "section-title" }, t("item.rel.title"), tip(t("item.rel.rule"))),
      h("div", { class: "form-grid" },
        field(t("item.rel.belongs"), kindSel),
        forField,
        dirField,
        field(t("item.rel.related"), listInput("related", form.related), t("item.rel.relatedHint")),
        form.kind === "collection" ? field(t("item.rel.contains"), listInput("contains", form.contains), t("item.listHint")) : null),
      form.addons?.length ? h("p", { class: "text-s text-muted" }, t("item.rel.addons", { list: form.addons.join(", ") })) : null);
  }

  /// New item: the ID is checked while typing (format, already in this project,
  /// already published) and suggested from the store domain and the name.
  function idField(nameInput) {
    const idInput = input("id", form.id, { placeholder: "de.example.app", class: "input mono", attrs: { "aria-describedby": "id-status id-permanent", spellcheck: "false", autocapitalize: "off" } });
    const status = h("p", { class: "id-status text-s", attrs: { id: "id-status", "aria-live": "polite" } });
    const use = button(t("item.idUse"), "id-suggestion", () => {
      idInput.value = use.dataset.id ?? "";
      touched = true;
      run();
    }, "quiet sm");
    use.hidden = true;
    let touched = !!form.id;
    let seq = 0;
    const run = async () => {
      const n = ++seq;
      const c = await api.itemIdCheck(idInput.value, nameInput.value).catch(() => null);
      if (!c || n !== seq)
        return;
      if (!touched && c.suggestion && idInput.value !== c.suggestion) {
        idInput.value = c.suggestion;
        return run();
      }
      use.dataset.id = c.suggestion;
      use.hidden = !c.suggestion || c.suggestion === idInput.value.trim() || c.status === "ok";
      use.textContent = t("item.idUse", { id: c.suggestion });
      const tone = c.status === "ok" ? "ok" : c.status === "empty" ? "muted" : "danger";
      status.className = `id-status text-s text-${tone}`;
      status.replaceChildren(svgIcon(c.status === "ok" ? "check" : c.status === "empty" ? "info" : "warning"), " ", t(`item.idStatus.${c.status}`, { id: c.id }));
      idInput.setAttribute("aria-invalid", String(!["ok", "empty"].includes(c.status)));
    };
    idInput.addEventListener("input", () => {
      touched = idInput.value.trim() !== "";
      run();
    });
    nameInput.addEventListener("input", () => {
      if (!touched)
        run();
    });
    run();
    return h("div", { class: "field id-field" },
      h("label", { class: "field-label", attrs: { for: "item-id" } }, t("item.id")),
      Object.assign(idInput, { id: "item-id" }),
      status,
      h("p", { class: "field-hint", attrs: { id: "id-permanent" } }, t("item.idPermanent")),
      use);
  }

  function mediaPanel() {
    const icon = h("div", { class: "icon-edit" }, form.icon_path ? thumb(form.icon_path_url, true) : thumb(form.icon));
    const iconInfo = h("p", { class: "text-muted text-s" });
    const iconDrop = dropZone(t("img.iconDrop"), t("img.iconDropHint"), async ([path]) => {
      try {
        const c = await api.imageCheck(path, "icon");
        if (!c.data_url) {
          toast(t("img.rejected"), "error", problemText(c.problem));
          return;
        }
        form.icon_path = path;
        form.icon_path_url = c.data_url;
        clear(icon);
        icon.appendChild(thumb(c.data_url, true));
        clear(iconInfo);
        iconInfo.append(t("img.size", { w: c.width, h: c.height, size: bytes(c.bytes) }), c.problem ? h("span", { class: "text-warn" }, ` ${problemText(c.problem)}`) : "");
      }
      catch (e) {
        fail(e);
      }
    }, "drop-icon");
    const shots = h("div", { class: "media-grid" });
    const paintShots = () => {
      clear(shots);
      form.media.forEach((m, i) => {
        shots.appendChild(h("figure", { class: "media-item", attrs: { "data-media": String(i) } },
          m.url ? thumb(m.url, true) : thumb(m.asset),
          h("input", { class: "input", name: `alt_${i}`, value: m.alt ?? "", placeholder: t("img.altPlaceholder"), ariaLabel: t("img.alt") }),
          h("div", { class: "media-actions" },
            h("button", { class: "btn btn-quiet btn-sm btn-icon", ariaLabel: t("img.up"), title: t("img.up"), disabled: i === 0, onClick: () => { syncTab(); [form.media[i - 1], form.media[i]] = [form.media[i], form.media[i - 1]]; paintShots(); } }, svgIcon("up")),
            h("button", { class: "btn btn-quiet btn-sm btn-icon", ariaLabel: t("img.remove"), title: t("img.remove"), onClick: () => { syncTab(); form.media.splice(i, 1); paintShots(); } }, svgIcon("trash")))));
      });
    };
    paintShots();
    const shotDrop = dropZone(t("img.shotDrop"), t("img.shotDropHint"), async (paths) => {
      syncTab();
      for (const path of paths) {
        try {
          const c = await api.imageCheck(path, "media");
          if (!c.data_url) {
            toast(t("img.rejected"), "error", problemText(c.problem));
            continue;
          }
          if (c.problem)
            toast(t("img.warning"), "info", problemText(c.problem));
          form.media.push({ asset: null, path, alt: "", url: c.data_url });
        }
        catch (e) {
          fail(e);
        }
      }
      paintShots();
    }, "drop-media", { multiple: true });
    content.append(
      h("section", { class: "section" }, h("h2", { class: "section-title" }, t("img.icon"), tip(t("img.iconRules"))), h("div", { class: "icon-row" }, icon, h("div", { class: "grow" }, iconDrop, iconInfo))),
      h("section", { class: "section" }, h("h2", { class: "section-title" }, t("img.shots"), tip(t("img.shotRules"))), shotDrop, shots));
  }

  function ratingRow(r, i) {
    const official = ["authority", "iarc"].includes(r.source);
    const badgeBox = h("div", { class: "badge-edit" });
    const paintBadge = () => {
      clear(badgeBox);
      if (r.badge?.asset || r.badge?.url)
        badgeBox.append(r.badge.url ? thumb(r.badge.url, true) : thumb(r.badge.asset), field(t("age.badgeAlt"), input(`badge_alt_${i}`, r.badge.alt ?? "")));
      badgeBox.append(dropZone(t("age.badgeDrop"), t("age.badgeDropHint"), async ([path]) => {
        const c = await api.imageCheck(path, "badge").catch(fail);
        if (!c?.data_url) {
          toast(t("img.rejected"), "error", problemText(c?.problem));
          return;
        }
        syncTab();
        form.ratings[i].badge = { asset: null, path, width: c.width, height: c.height, alt: form.ratings[i].badge?.alt ?? "", url: c.data_url };
        paint();
      }, `drop-badge-${i}`));
    };
    if (official)
      paintBadge();
    return h("fieldset", { class: "rating-edit", attrs: { "data-rating": String(i) } },
      h("legend", null, r.system || t("age.new")),
      h("div", { class: "form-grid" },
        field(t("age.system"), select(`system_${i}`, SYSTEMS.map((s) => [s, tOr(`age.sys.${s}`, s)]), r.system || "x-self")),
        field(t("age.regions"), listInput(`regions_${i}`, r.regions?.length ? r.regions : ["*"]), t("age.regionsHint")),
        field(t("age.kind"), select(`kind_${i}`, RATING_TYPES.map((k) => [k, t(`age.type.${k}`)]), r.kind || "min_age")),
        field(t("age.value"), input(`value_${i}`, r.value ?? ""), t("age.valueHint")),
        field(t("age.minAge"), input(`min_age_${i}`, r.min_age ?? "", { type: "number", min: "0", max: "21", class: "input input-num" })),
        field(t("age.source"), select(`source_${i}`, SOURCES.map((s) => [s, t(`age.src.${s}`)]), r.source || "self"), t("age.sourceHint")),
        official ? field(t("age.certificate"), input(`certificate_${i}`, r.certificate ?? "")) : null,
        field(t("age.label"), input(`label_${i}`, r.label ?? ""), t("age.labelHint"), true),
        field(t("age.descriptors"), listInput(`descriptors_${i}`, r.descriptors), t("age.descriptorsHint")),
        field(t("age.interactive"), listInput(`interactive_${i}`, r.interactive), t("age.interactiveHint"))),
      official ? badgeBox : null,
      h("div", { class: "form-actions" }, button(t("age.remove"), `rating-remove-${i}`, () => { syncTab(); form.ratings.splice(i, 1); paint(); }, "quiet", "trash")));
  }

  function agePanel() {
    content.append(
      h("h2", { class: "section-title age-title" }, t("item.tab.age"), tip(t("age.intro"))),
      ...form.ratings.map(ratingRow),
      h("div", { class: "form-actions" },
        button(t("age.addSelf"), "rating-add-self", () => { syncTab(); form.ratings.push({ system: "x-self", regions: ["*"], kind: "exempt", value: "", min_age: 0, source: "self", label: t("age.selfLabel"), descriptors: [], interactive: [] }); paint(); }, "", "plus"),
        button(t("age.addUsk"), "rating-add-usk", () => { syncTab(); form.ratings.push({ system: "USK", regions: ["DE"], kind: "min_age", value: "12", min_age: 12, source: "authority", certificate: "", label: t("age.uskLabel"), descriptors: [], interactive: [] }); paint(); }, "", "plus")));
  }

  function accessPanel() {
    const all = form.markets.length === 0;
    const markets = listInput("markets", form.markets, { placeholder: "DE, AT, EU", disabled: all });
    const allBox = check("markets_all", t("access.everywhere"), all, t("access.everywhereHint"));
    allBox.querySelector("input")?.addEventListener("change", (e) => { markets.disabled = e.target.checked; });
    content.append(h("div", { class: "form-grid" },
      field(t("access.access"), select("access", ACCESS.map((a) => [a, t(`access.${a}`)]), form.access), t("access.accessHint"), true),
      field(t("access.price"), input("price", form.price, { placeholder: "19.99", class: "input input-num" }), t("access.priceHint")),
      field(t("access.currency"), select("currency", [["EUR", "EUR"], ["USD", "USD"], ["GBP", "GBP"], ["CHF", "CHF"]], form.currency || "EUR")),
      field(t("access.shop"), input("external_purchase_url", form.external_purchase_url, { placeholder: "https://" }), t("access.shopHint"), true)),
    h("section", { class: "section" }, h("h2", { class: "section-title" }, t("access.markets"), tip(t("access.marketsText"))), allBox, field(t("access.marketList"), markets, t("access.marketHint"))));
  }

  function releasesPanel() {
    platformReleases(content, id);
  }

  function previewPanel() {
    const frame = h("div", { class: "preview-frame" });
    const country = select("preview_country", COUNTRIES.map((c) => [c, c]), "DE");
    const load = () => api.itemPreview(id, country.value).then((p) => {
      clear(frame);
      setAccent(frame, p.accent);
      const install = actionButton({ progressLabel: t("preview.install") });
      install.set({ label: t("preview.install"), filled: true, disabled: true });
      frame.append(...productView(p, { action: install.el, tools: [h("span", { class: "text-muted text-s" }, t("preview.note"))] }));
    }, fail);
    country.addEventListener("change", load);
    content.append(h("div", { class: "preview-bar" }, field(t("preview.country"), country, t("preview.countryHint"))), frame);
    load();
  }

  if (id)
    api.itemGet(id).then((f) => {
      form = f;
      paint();
    }, (e) => {
      fail(e);
      go({ page: "items" });
    });
  else
    api.storeGet().then((st) => {
      form.markets = st.markets ?? [];
      paint();
    }, () => paint());
}
