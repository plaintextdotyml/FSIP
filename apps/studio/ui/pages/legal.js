// Legal details (block `legal`, A10) as a form; private or business operator.
import { h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { field, input, select } from "../form.js";

/** Fields; `l` is the LegalForm of the core (or a draft). */
export function legalFields(l) {
  const kind = select("business", [["private", t("legal.private")], ["business", t("legal.business")]], l.business ? "business" : "private");
  const note = h("p", { class: "note note-info field-wide" }, svgIcon("info"), h("span", null, t(l.business ? "legal.businessNote" : "legal.privateNote")));
  kind.addEventListener("change", () => {
    note.lastChild.textContent = t(kind.value === "business" ? "legal.businessNote" : "legal.privateNote");
  });
  return [
    field(t("legal.kind"), kind, t("legal.kindHint")),
    note,
    field(t("legal.name"), input("legal_name", l.name ?? "", { autocomplete: "organization" }), t("legal.nameHint")),
    field(t("legal.form"), input("legal_form", l.form ?? "")),
    field(t("legal.address"), input("address", l.address ?? "", { autocomplete: "street-address" }), t("legal.addressHint"), true),
    field(t("legal.email"), input("email", l.email ?? "", { type: "email", autocomplete: "email" })),
    field(t("legal.phone"), input("phone", l.phone ?? "", { type: "tel" })),
    field(t("legal.register"), input("register", l.register ?? ""), t("legal.registerHint")),
    field(t("legal.vat"), input("vat_id", l.vat_id ?? "")),
    field(t("legal.country"), input("country", l.country ?? "DE", { maxLength: 2, class: "input input-num" })),
    field(t("legal.support"), input("support_email", l.support_email ?? "", { type: "email" }), t("legal.supportHint")),
    field(t("legal.terms"), input("terms_url", l.terms_url ?? "", { placeholder: "https://" })),
    field(t("legal.privacy"), input("privacy_url", l.privacy_url ?? "", { placeholder: "https://" })),
  ];
}
