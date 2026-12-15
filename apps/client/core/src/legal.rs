//! Country profiles in the client (change 2027-01-I, appendix B4): "offered, not enforced".
//!
//! * **Display rules** (age rating, provider details, prices with tax notice,
//!   privacy and legal links): the client always shows them when details exist.
//! * **Blocks and required flows** (blocking purchases, required consents, statutory
//!   button texts) only apply when the profile is **activated**: the store declares it
//!   in `legal.profiles`, the policy requires it, or the user turns on "Always apply
//!   country rules".
//! * Rules with `confidence: "unclear"` never block; if `review_by` has passed,
//!   `block_purchase` only counts as a warning.
//!
//! Not legal advice: the client never promises that a store is "legally reviewed".

use std::collections::BTreeSet;

use fsip_profiles::{Label, Profile};
use fsip_protocol::{Legal, ServerManifest};
use serde::Serialize;

use crate::core::ClientCore;
use crate::error::Result;
use crate::net::Transport;
use crate::servers::ServerRecord;
use crate::text::Localizer;

/// How a profile was activated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    /// The store declares the profile (`legal.profiles`).
    Declared,
    /// The device policy requires it.
    Policy,
    /// The user turned on "Always apply country rules".
    User,
}

/// Details of the user's own country profile (date, notice, activation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileInfo {
    /// Code (`DE`, `EU`, `US`).
    pub code: String,
    /// Name in the UI language.
    pub name: String,
    /// Version.
    pub version: String,
    /// Legal status date.
    pub as_of: String,
    /// Outdated after this.
    pub review_by: String,
    /// `draft`, `reviewed` …
    pub status: String,
    /// Activated (blocks and required flows apply).
    pub active: bool,
    /// What activated it.
    pub activation: Option<Activation>,
    /// The store declares the profile.
    pub declared_by_store: bool,
    /// `review_by` has passed.
    pub stale: bool,
    /// The profile's "not legal advice" notice.
    pub disclaimer: Option<String>,
}

/// An applied (or only displayed) profile.
#[derive(Debug, Clone)]
pub struct Applied {
    /// Profile (with inheritance).
    pub profile: Profile,
    /// Details for the UI.
    pub info: ProfileInfo,
}

impl Applied {
    /// Blocks and required flows apply.
    pub fn active(&self) -> bool {
        self.info.active
    }
}

/// Price for display (price type per profile).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriceView {
    /// Amount (decimal string).
    pub amount: String,
    /// Currency (ISO 4217).
    pub currency: String,
    /// Price excluding tax.
    pub net: bool,
    /// Tax is added at checkout (USA, Canada).
    pub plus_tax: bool,
    /// The profile's notice about included tax ("inkl. MwSt.", "税込").
    pub tax_note: Option<Label>,
    /// Name of the tax ("Sales tax").
    pub tax_name: Option<Label>,
    /// Lowest price of the last 30 days.
    pub previous_lowest: Option<String>,
    /// Personalized price.
    pub personalised: bool,
}

/// A legal or privacy link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegalLink {
    /// `terms`, `privacy`, `privacy_requests`, `do_not_sell`, `accessibility`,
    /// `commerce_disclosure`, `refund_policy`, `withdrawal`, `cancel`, `transparency`.
    pub kind: String,
    /// Address (`https` only).
    pub url: String,
    /// Host (shown before opening).
    pub host: String,
    /// Statutory name from the profile (Japan: "特定商取引法に基づく表記").
    pub label: Option<Label>,
}

/// A row of the "Provider and legal" page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegalRow {
    /// Key for the UI text (`legal.row.<key>`).
    pub key: String,
    /// Value (store data).
    pub value: String,
    /// Label from the profile (e.g. tax number "USt-IdNr.").
    pub label: Option<Label>,
}

/// "Provider and legal" page of a store (spec §4.2: all available details).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegalView {
    /// Store.
    pub server_id: String,
    /// Store name.
    pub store_name: String,
    /// Operator and further details.
    pub rows: Vec<LegalRow>,
    /// Links.
    pub links: Vec<LegalLink>,
    /// Storage locations of personal data.
    pub data_locations: Vec<String>,
    /// Notice on export control and sanctions (store text).
    pub export_notice: Option<String>,
    /// Profile of the user's own country.
    pub profile: Option<ProfileInfo>,
    /// The bundled profiles could not be verified.
    pub profiles_error: Option<String>,
    /// Commercial details missing (notice only).
    pub operator_missing: bool,
}

/// Result of the pre-purchase check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PurchaseGate {
    /// Reason for the block (code for `prod.block.<code>`).
    pub blocked: Option<String>,
    /// Basis (e.g. "§ 5 DDG") for the (i).
    pub basis: Option<String>,
    /// Notices without a block (`stale_profile`, `not_declared`, …).
    pub notes: Vec<String>,
}

pub(crate) fn https_host(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    (u.scheme() == "https").then(|| u.host_str().map(str::to_owned))?
}

pub(crate) fn today(now: i64) -> String {
    fsip_protocol::UtcTime::from_unix(now)
        .map(|t| t.to_string())
        .unwrap_or_default()
        .chars()
        .take(10)
        .collect()
}

/// Activation per spec §4.1.3.
pub(crate) fn activation(
    code: &str,
    country: &str,
    legal: Option<&Legal>,
    policy: &fsip_policy::Policy,
    user_always: bool,
) -> Option<Activation> {
    let declared = legal.is_some_and(|l| l.declares(code) || l.declares(country));
    if declared {
        Some(Activation::Declared)
    } else if policy.legal.requires(code, country) {
        Some(Activation::Policy)
    } else if user_always {
        Some(Activation::User)
    } else {
        None
    }
}

/// Profile of the country with activation for a store (the store's `legal`, `None` for
/// a preview without a store).
pub fn applied_for(
    country: &str,
    legal: Option<&Legal>,
    policy: &fsip_policy::Policy,
    user_always: bool,
    langs: &[String],
    now: i64,
) -> Option<Applied> {
    let set = fsip_profiles::bundled().ok()?;
    let profile = set.resolve(country)?;
    let code = profile.code().to_owned();
    let act = activation(&code, country, legal, policy, user_always);
    let info = ProfileInfo {
        name: profile.name(langs),
        version: profile.version().to_owned(),
        as_of: profile.as_of().to_owned(),
        review_by: profile.review_by().to_owned(),
        status: profile.status().to_owned(),
        active: act.is_some(),
        activation: act,
        declared_by_store: legal.is_some_and(|l| l.declares(&code) || l.declares(country)),
        stale: profile.is_stale(&today(now)),
        disclaimer: profile.disclaimer(langs).map(|l| l.text),
        code,
    };
    Some(Applied { profile, info })
}

/// Price for display per profile (gross with notice, net with "plus tax").
pub fn price_view(
    price: &fsip_protocol::Price,
    applied: Option<&Applied>,
    langs: &[String],
) -> PriceView {
    let net = price.price_type == fsip_protocol::PriceType::Net;
    let profile = applied.map(|a| &a.profile);
    PriceView {
        amount: price.amount.clone(),
        currency: price.currency.clone(),
        net,
        plus_tax: net,
        tax_note: (!net)
            .then(|| profile.and_then(|p| p.tax_included_note(langs)))
            .flatten(),
        tax_name: profile.and_then(|p| p.tax_name(langs)),
        previous_lowest: price.previous_lowest.clone(),
        personalised: price.personalised == Some(true),
    }
}

/// The store's legal and privacy links (always shown, if present).
pub fn links(legal: Option<&Legal>, applied: Option<&Applied>, langs: &[String]) -> Vec<LegalLink> {
    let Some(l) = legal else { return Vec::new() };
    let disclosure_label = applied.and_then(|a| {
        // Japan: name of the required page from the profile (rule with this field).
        a.profile
            .rules()
            .into_iter()
            .find(|r| {
                r.fields
                    .iter()
                    .any(|f| f == "legal.commerce_disclosure_url")
            })
            .and_then(|_| {
                a.profile
                    .raw()
                    .pointer("/purchase/commerce_disclosure_title")
                    .cloned()
                    .map(|v| a.profile.text(Some(&v), langs))
                    .unwrap_or_else(|| {
                        (a.profile.code() == "JP").then(|| Label {
                            text: "特定商取引法に基づく表記".into(),
                            lang: "ja".into(),
                        })
                    })
            })
    });
    let mut out = Vec::new();
    let mut push = |kind: &str, url: Option<&String>, label: Option<Label>| {
        if let Some(u) = url {
            if let Some(host) = https_host(u) {
                out.push(LegalLink {
                    kind: kind.into(),
                    url: u.clone(),
                    host,
                    label,
                });
            }
        }
    };
    push("terms", l.terms_url.as_ref(), None);
    push("privacy", l.privacy_url.as_ref(), None);
    push("privacy_requests", l.privacy_requests_url.as_ref(), None);
    push(
        "do_not_sell",
        l.privacy_choices
            .as_ref()
            .and_then(|p| p.do_not_sell_url.as_ref()),
        None,
    );
    push(
        "commerce_disclosure",
        l.commerce_disclosure_url.as_ref(),
        disclosure_label,
    );
    push("refund_policy", l.refund_policy_url.as_ref(), None);
    push(
        "accessibility",
        l.accessibility_statement_url.as_ref(),
        None,
    );
    push("withdrawal", l.withdrawal_url.as_ref(), None);
    push("cancel", l.cancel_url.as_ref(), None);
    push("transparency", l.transparency_report_url.as_ref(), None);
    out
}

/// Is the server public (access `public`/`public_login` or unspecified)?
pub(crate) fn is_public(m: &ServerManifest) -> bool {
    matches!(
        m.access,
        Some(fsip_protocol::ServerAccess::Public | fsip_protocol::ServerAccess::PublicLogin) | None
    )
}

/// Free per the catalog entry (access `free` or price 0).
pub(crate) fn entry_free(e: &fsip_protocol::EntrySummary) -> bool {
    e.access == fsip_protocol::ItemAccess::Free
        || matches!(&e.price_hint, Some(fsip_protocol::catalog::PriceHint::Price(p))
            if !p.amount.bytes().any(|b| (b'1'..=b'9').contains(&b)))
}

/// Market verdict for an entry: the item's `markets`/`markets_exclude`, block list
/// and the store's market rules. High-risk countries are blocked by the server, not the client
/// (spec §4.7.5).
pub fn entry_verdict(
    e: &fsip_protocol::EntrySummary,
    markets: Option<&fsip_protocol::markets::MarketsBlock>,
    legal: Option<&Legal>,
    country: &str,
) -> fsip_protocol::markets::MarketVerdict {
    use fsip_protocol::markets::{self as m, ItemFacts, MarketVerdict};
    if !m::includes(e.markets.as_deref(), Some(country))
        || m::excluded(e.markets_exclude.as_deref(), Some(country))
    {
        return MarketVerdict::NotAvailable;
    }
    let kind = e.kind.to_string();
    m::evaluate(
        markets,
        legal.and_then(|l| l.markets_exclude.as_deref()),
        Some(country),
        &ItemFacts {
            id: e.id.as_str(),
            kind: Some(&kind),
            edition: e.edition.as_deref(),
            free: entry_free(e),
        },
    )
}

/// Conditions the client knows itself (for the rules' `when`).
pub(crate) fn client_conditions(
    legal: Option<&Legal>,
    public: bool,
    sells: bool,
    kind: Option<&str>,
    subscription: bool,
) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if sells || public {
        set.insert("commercial".to_owned());
    }
    if sells {
        for c in [
            "sells_to_consumers",
            "consumer_offer",
            "digital_content_immediate",
            "revocable_digital_good",
        ] {
            set.insert(c.to_owned());
        }
    }
    if subscription {
        set.insert("subscriptions".into());
    }
    if let Some(k) = kind {
        set.insert(format!("kind_{k}"));
    }
    if legal.and_then(|l| l.dsa.as_ref()).and_then(|d| d.hosting) == Some(true) {
        set.insert("hosting".into());
    }
    set
}

/// Pre-purchase check on the product page: required operator details and
/// price type. Only with an activated profile; `unclear` never blocks; outdated → warning.
pub fn purchase_gate(
    applied: Option<&Applied>,
    legal: Option<&Legal>,
    price: Option<&fsip_protocol::Price>,
    conditions: &BTreeSet<String>,
) -> PurchaseGate {
    let mut g = PurchaseGate::default();
    let Some(a) = applied else {
        return g;
    };
    if !a.active() {
        g.notes.push("not_declared".into());
        return g;
    }
    let stale = a.info.stale;
    if stale {
        g.notes.push("stale_profile".into());
    }
    let doc = serde_json::json!({
        "legal": legal.map(serde_json::to_value).and_then(std::result::Result::ok),
    });
    for r in a.profile.rules() {
        if !r.may_block() || !fsip_profiles::conditions_hold(r.when.as_deref(), conditions) {
            continue;
        }
        let legal_fields: Vec<&String> = r
            .fields
            .iter()
            .filter(|f| f.starts_with("legal."))
            .collect();
        let missing = !legal_fields.is_empty()
            && legal_fields
                .iter()
                .any(|f| !fsip_profiles::field_present(&doc, f));
        let price_rule = r.area == "price"
            && a.profile.consumer_price() == "gross"
            && price.is_some_and(|p| p.price_type != fsip_protocol::PriceType::Gross);
        if missing || price_rule {
            let code = if price_rule {
                "gross_price"
            } else if r.area == "operator_identity" {
                "operator_identity"
            } else {
                "profile_rule"
            };
            if stale {
                g.notes.push(code.to_owned());
            } else if g.blocked.is_none() {
                g.blocked = Some(code.to_owned());
                g.basis = Some(r.basis.clone());
            }
        }
    }
    g
}

impl<T: Transport> ClientCore<T> {
    /// Profile of the user's own country for a store.
    pub(crate) fn applied_profile(&self, legal: Option<&Legal>) -> Option<Applied> {
        let always = self
            .ui_prefs()
            .map(|u| u.apply_country_rules)
            .unwrap_or(false);
        applied_for(
            &self.country(),
            legal,
            &self.policy,
            always,
            &self.languages(),
            self.now(),
        )
    }

    /// Error while verifying the bundled profiles (signature, hash, schema).
    pub fn profiles_error(&self) -> Option<String> {
        fsip_profiles::bundled().err().map(|e| e.to_string())
    }

    /// "Provider and legal" page of a store: all available details (spec §4.2).
    pub fn store_legal(&self, id: &fsip_protocol::ServerId) -> Result<LegalView> {
        let rec: ServerRecord = self.record(id)?;
        let langs = self.languages();
        let l = Localizer::new(&langs);
        let legal = rec.manifest.legal.as_ref();
        let applied = self.applied_profile(legal);
        let mut rows = Vec::new();
        let mut row = |key: &str, v: Option<String>, label: Option<Label>| {
            if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
                rows.push(LegalRow {
                    key: key.into(),
                    value: v,
                    label,
                });
            }
        };
        if let Some(lg) = legal {
            if let Some(o) = &lg.operator {
                row("operator", Some(o.name.clone()), None);
                row("form", o.form.clone(), None);
                row(
                    "representatives",
                    o.legal_representatives.as_ref().map(|v| v.join(", ")),
                    None,
                );
                row("address", o.address.clone(), None);
                row("email", o.email.clone(), None);
                row("phone", o.phone.clone(), None);
                row("register", o.register.clone(), None);
                row("capital", o.capital.clone(), None);
                row("authority", o.supervisory_authority.clone(), None);
            }
            for t in lg.tax_ids() {
                let label = applied
                    .as_ref()
                    .and_then(|a| a.profile.seller_tax_id(&langs))
                    .filter(|s| s.scheme == t.scheme)
                    .and_then(|s| s.label);
                row(
                    &format!("tax_id.{}", t.scheme),
                    Some(t.value.clone()),
                    label,
                );
            }
            for r in lg.representatives.iter().flatten() {
                row(
                    &format!("representative.{}", r.basis),
                    Some(
                        [Some(r.name.clone()), r.address.clone(), r.email.clone()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                    None,
                );
            }
            let contact = |c: &fsip_protocol::server_manifest::Contact| {
                [
                    Some(c.name.clone()),
                    c.address.clone(),
                    c.email.clone(),
                    c.phone.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ")
            };
            row(
                "editorial",
                lg.editorial_responsible.as_ref().map(contact),
                None,
            );
            row(
                "publication_director",
                lg.publication_director.clone(),
                None,
            );
            row(
                "hosting_provider",
                lg.hosting_provider.as_ref().map(contact),
                None,
            );
            row(
                "youth_protection",
                lg.youth_protection_officer.as_ref().map(contact),
                None,
            );
            row(
                "privacy_officer",
                lg.privacy_officer.as_ref().map(contact),
                None,
            );
            for c in lg.contact_points.iter().flatten() {
                row(
                    &format!("contact.{}", c.audience.as_deref().unwrap_or("users")),
                    c.email
                        .clone()
                        .or_else(|| c.url.clone())
                        .or_else(|| c.phone.clone()),
                    None,
                );
            }
            if let Some(d) = &lg.dispute_resolution {
                row(
                    "dispute",
                    Some(match (d.participates, &d.body) {
                        (Some(true), Some(b)) => b.clone(),
                        (Some(true), None) => "yes".into(),
                        (Some(false), _) => "no".into(),
                        (None, b) => b.clone().unwrap_or_default(),
                    }),
                    None,
                );
                row("mediator", d.mediator.clone(), None);
            }
            row("seat", lg.country.clone(), None);
        }
        Ok(LegalView {
            server_id: id.to_string(),
            store_name: l.text(&rec.manifest.server.name),
            links: links(legal, applied.as_ref(), &langs),
            rows,
            data_locations: legal
                .and_then(|lg| lg.data_locations.clone())
                .unwrap_or_default(),
            export_notice: legal
                .and_then(|lg| lg.export.as_ref())
                .and_then(|e| l.opt(e.notice.as_ref())),
            profile: applied.map(|a| a.info),
            profiles_error: self.profiles_error(),
            operator_missing: !legal.is_some_and(Legal::has_operator_identity),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(legal: serde_json::Value) -> ServerManifest {
        serde_json::from_value(json!({
            "fsip": ["2027-01"], "version": 1, "server": {"name": "S"},
            "id": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            "access": "public", "legal": legal
        }))
        .unwrap()
    }

    fn langs() -> Vec<String> {
        vec!["en".into()]
    }

    #[test]
    fn de_blocks_only_when_declared_or_policy() {
        let policy = fsip_policy::Policy::default();
        let m = manifest(json!({}));
        let conds = client_conditions(m.legal.as_ref(), true, true, Some("app"), false);
        // Not declared: no block, notice only.
        let a = applied_for(
            "DE",
            m.legal.as_ref(),
            &policy,
            false,
            &langs(),
            1_798_000_000,
        )
        .unwrap();
        assert!(!a.active());
        let g = purchase_gate(Some(&a), m.legal.as_ref(), None, &conds);
        assert_eq!(g.blocked, None);
        assert_eq!(g.notes, ["not_declared"]);
        // Declared: provider details missing → block per § 5 DDG.
        let m2 = manifest(json!({"profiles": [{"code": "DE", "version": "2027-01-draft.1"}]}));
        let a2 = applied_for(
            "DE",
            m2.legal.as_ref(),
            &policy,
            false,
            &langs(),
            1_798_000_000,
        )
        .unwrap();
        assert_eq!(a2.info.activation, Some(Activation::Declared));
        let g2 = purchase_gate(Some(&a2), m2.legal.as_ref(), None, &conds);
        assert_eq!(g2.blocked.as_deref(), Some("operator_identity"));
        assert!(g2.basis.unwrap().contains("DDG"));
        // The policy requires it.
        let mut p = fsip_policy::Policy::default();
        p.legal.apply_profiles = vec!["*".into()];
        let a3 = applied_for("DE", m.legal.as_ref(), &p, false, &langs(), 1_798_000_000).unwrap();
        assert_eq!(a3.info.activation, Some(Activation::Policy));
        assert!(
            purchase_gate(Some(&a3), m.legal.as_ref(), None, &conds)
                .blocked
                .is_some()
        );
        // With complete details: allowed. Net price in DE: blocked.
        let ok = manifest(json!({"profiles": [{"code": "DE"}],
            "operator": {"name": "X GmbH", "address": "Weg 1", "email": "a@b.de"}}));
        let a4 = applied_for(
            "DE",
            ok.legal.as_ref(),
            &policy,
            false,
            &langs(),
            1_798_000_000,
        )
        .unwrap();
        assert_eq!(
            purchase_gate(Some(&a4), ok.legal.as_ref(), None, &conds).blocked,
            None
        );
        let net: fsip_protocol::Price = serde_json::from_value(
            json!({"amount": "10.00", "currency": "EUR", "price_type": "net"}),
        )
        .unwrap();
        assert_eq!(
            purchase_gate(Some(&a4), ok.legal.as_ref(), Some(&net), &conds)
                .blocked
                .as_deref(),
            Some("gross_price")
        );
        // Outdated profile (after review_by): warning only.
        let late = applied_for(
            "DE",
            m2.legal.as_ref(),
            &policy,
            false,
            &langs(),
            1_830_000_000,
        )
        .unwrap();
        assert!(late.info.stale);
        let g5 = purchase_gate(Some(&late), m2.legal.as_ref(), None, &conds);
        assert_eq!(g5.blocked, None);
        assert!(g5.notes.contains(&"stale_profile".to_owned()));
    }

    #[test]
    fn prices_and_links() {
        let us = applied_for(
            "US",
            None,
            &fsip_policy::Policy::default(),
            false,
            &langs(),
            0,
        )
        .unwrap();
        let p: fsip_protocol::Price = serde_json::from_value(
            json!({"amount": "19.99", "currency": "USD", "price_type": "net"}),
        )
        .unwrap();
        let v = price_view(&p, Some(&us), &langs());
        assert!(v.net && v.plus_tax && v.tax_note.is_none());
        let de = applied_for(
            "DE",
            None,
            &fsip_policy::Policy::default(),
            false,
            &langs(),
            0,
        )
        .unwrap();
        let g: fsip_protocol::Price = serde_json::from_value(
            json!({"amount": "19.99", "currency": "EUR", "price_type": "gross"}),
        )
        .unwrap();
        assert_eq!(
            price_view(&g, Some(&de), &langs()).tax_note.unwrap().text,
            "inkl. MwSt."
        );
        let jp = applied_for(
            "JP",
            None,
            &fsip_policy::Policy::default(),
            false,
            &langs(),
            0,
        )
        .unwrap();
        let m = manifest(
            json!({"commerce_disclosure_url": "https://shop.example/tokushoho",
            "privacy_url": "https://shop.example/privacy", "terms_url": "http://insecure.example/"}),
        );
        let ls = links(m.legal.as_ref(), Some(&jp), &langs());
        assert_eq!(ls.len(), 2, "https only");
        let d = ls.iter().find(|l| l.kind == "commerce_disclosure").unwrap();
        assert_eq!(d.label.as_ref().unwrap().text, "特定商取引法に基づく表記");
    }
}
