//! "Markets & legal" wizard (change 2027-01-I): per country, activate the
//! country profile **or** restrict the offer ("Free content only", "Documents
//! only", "Demos only", "Show but don't sell"), answer the profile's questions,
//! checklist with a traffic light per rule, enter required details directly. High-risk
//! countries (Russia, embargoed countries) are locked until the operator confirms in
//! a dialog with their name; the confirmation is recorded in the server's audit log.
//!
//! Result: `legal.json` (`profiles`, `markets_exclude`) and `markets.json`
//! (`rules`, `unlocked`); both go into the server manifest when publishing.
//! The answers (conditions) stay in `studio.json` and are not published.
//!
//! A tool, not legal advice.

use std::collections::BTreeSet;

use fsip_protocol::markets::{HIGH_RISK, MarketAllow, MarketRule, MarketsBlock};
use fsip_protocol::{Item, Legal};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// Restrictions the wizard offers.
pub const RESTRICTIONS: [&str; 4] = ["free", "documents", "demos", "show_only"];

/// Choice for a country (in `studio.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryChoice {
    /// Country or group (`DE`, `EU`, `JP`).
    pub code: String,
    /// `profile` (activate profile) or `restricted` (restrict the offer).
    pub mode: String,
    /// With `restricted`: `free`, `documents`, `demos`, `show_only`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restriction: Option<String>,
}

/// Confirmation for a high-risk country.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighRiskAck {
    /// Country.
    pub code: String,
    /// Name of the confirming person.
    pub name: String,
    /// Time (RFC 3339).
    pub at: String,
    /// Version of the profile whose warning was shown.
    pub profile_version: String,
    /// Recorded in the server's audit log.
    #[serde(default)]
    pub logged: bool,
}

/// Wizard state (in `studio.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarketsMeta {
    /// Countries with a profile or restriction.
    pub countries: Vec<CountryChoice>,
    /// Conditions answered "Yes" (`sells_to_consumers`, `hosting` …).
    pub conditions: Vec<String>,
    /// Confirmations for high-risk countries.
    pub unlocks: Vec<HighRiskAck>,
}

/// Row of the country list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CountryRow {
    /// Code.
    pub code: String,
    /// Name (English).
    pub name: String,
    /// `normal`, `elevated`, `high`.
    pub risk_level: String,
    /// `off`, `profile`, `restricted`, `locked` (high risk, not unlocked).
    pub mode: String,
    /// Restriction.
    pub restriction: Option<String>,
    /// Open required items for a full sale.
    pub missing: usize,
}

/// Status of a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldState {
    /// Path (`legal.operator.phone`).
    pub path: String,
    /// Present.
    pub present: bool,
    /// Can be entered directly in the wizard.
    pub editable: bool,
    /// Current value (for editable fields).
    pub value: String,
}

/// Checklist item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckItem {
    /// Rule ID.
    pub id: String,
    /// `must`, `should`, `may`.
    pub level: String,
    /// `ok`, `missing`, `todo` (no checkable field), `na` (condition does not apply).
    pub status: String,
    /// Text (German, as in the profile).
    pub text: String,
    /// Legal basis.
    pub basis: String,
    /// `sure`, `likely`, `unclear`.
    pub confidence: String,
    /// Fields.
    pub fields: Vec<FieldState>,
    /// First source: title and address.
    pub source: Option<(String, String)>,
    /// Short note for operators (English, appendix B4), otherwise empty.
    pub hint: String,
    /// What to do in Studio.
    pub do_text: String,
    /// Field or view for "Fix".
    pub go: Option<String>,
    /// Sources for "Learn more" (official ones first).
    pub sources: Vec<fsip_profiles::SourceInfo>,
    /// Official reference not yet documented.
    pub pending: bool,
}

/// Profile question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionView {
    /// ID.
    pub id: String,
    /// Question (English, otherwise German).
    pub ask: String,
    /// Condition that "Yes" sets.
    pub sets: Option<String>,
    /// Answered "Yes".
    pub yes: bool,
}

/// Detail view of a country.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CountryDetail {
    /// Row.
    pub row: CountryRow,
    /// Version, date, review date, status of the profile.
    pub version: String,
    /// Legal status date.
    pub as_of: String,
    /// Outdated after this.
    pub review_by: String,
    /// `draft` …
    pub status: String,
    /// Questions.
    pub questions: Vec<QuestionView>,
    /// Checklist (rules for the operator).
    pub checklist: Vec<CheckItem>,
    /// Required details missing for a full sale.
    pub missing_fields: Vec<FieldState>,
    /// Warning for high-risk countries.
    pub high_risk_notice: Option<String>,
    /// Sanctions regime.
    pub regimes: Vec<String>,
    /// Confirmation, if unlocked.
    pub unlock: Option<HighRiskAck>,
}

/// Wizard overview.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarketsView {
    /// Countries.
    pub countries: Vec<CountryRow>,
    /// Profile package (version, publisher key).
    pub bundle: String,
    /// Error while checking the profiles.
    pub error: Option<String>,
    /// Content per kind, for the restrictions (number of demos, documents, free items).
    pub demo_items: usize,
    /// Documents.
    pub document_items: usize,
    /// Free content.
    pub free_items: usize,
}

const EDITABLE: [&str; 21] = [
    "legal.operator.name",
    "legal.operator.form",
    "legal.operator.address",
    "legal.operator.email",
    "legal.operator.phone",
    "legal.operator.register",
    "legal.operator.capital",
    "legal.operator.supervisory_authority",
    "legal.operator.legal_representatives",
    "legal.terms_url",
    "legal.privacy_url",
    "legal.privacy_requests_url",
    "legal.privacy_choices.do_not_sell_url",
    "legal.accessibility_statement_url",
    "legal.commerce_disclosure_url",
    "legal.refund_policy_url",
    "legal.withdrawal_url",
    "legal.cancel_url",
    "legal.publication_director",
    "legal.dispute_resolution.body",
    "legal.data_locations",
];

/// `legal.dispute_resolution` is entered as the name of the body.
fn normalize(path: &str) -> &str {
    if path == "legal.dispute_resolution" {
        "legal.dispute_resolution.body"
    } else {
        path
    }
}

fn editable(path: &str) -> bool {
    let path = normalize(path);
    EDITABLE.contains(&path)
        || path.starts_with("legal.operator.tax_ids[scheme=")
        || [
            "legal.editorial_responsible",
            "legal.hosting_provider",
            "legal.youth_protection_officer",
            "legal.privacy_officer",
        ]
        .iter()
        .any(|p| path == *p || path == format!("{p}.name"))
}

fn current_value(doc: &Value, path: &str) -> String {
    let path = normalize(path);
    let rel = path.strip_prefix("legal.").unwrap_or(path);
    if let Some(scheme) = rel
        .strip_prefix("operator.tax_ids[scheme=")
        .and_then(|s| s.strip_suffix(']'))
    {
        let first = scheme.split('|').next().unwrap_or("");
        return doc
            .pointer("/legal/operator/tax_ids")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|t| t["scheme"] == first))
            .and_then(|t| t["value"].as_str())
            .unwrap_or("")
            .to_owned();
    }
    let ptr = format!("/legal/{}", rel.replace('.', "/"));
    match doc.pointer(&ptr) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::Object(o)) => o
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        _ => String::new(),
    }
}

/// Sets a field in `legal` (JSON) from an input; empty removes it.
pub fn set_legal_field(legal: &Legal, path: &str, value: &str) -> Result<Legal> {
    let path = normalize(path);
    if !editable(path) {
        return Err(invalid(format!("{path} cannot be edited here")).with("field", "value"));
    }
    let v = value.trim();
    let mut doc = serde_json::to_value(legal).map_err(|e| StudioError::new("io", e.to_string()))?;
    let rel = path.strip_prefix("legal.").unwrap_or(path);
    let is_url = rel.ends_with("_url");
    if is_url && !v.is_empty() && !v.starts_with("https://") {
        return Err(invalid("address must start with https://").with("field", "value"));
    }
    if let Some(scheme) = rel
        .strip_prefix("operator.tax_ids[scheme=")
        .and_then(|s| s.strip_suffix(']'))
    {
        let scheme = scheme.split('|').next().unwrap_or("").to_owned();
        let op = doc.as_object_mut().map(|o| {
            o.entry("operator")
                .or_insert_with(|| serde_json::json!({"name": ""}))
        });
        if let Some(op) = op.and_then(Value::as_object_mut) {
            let ids = op
                .entry("tax_ids")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(a) = ids.as_array_mut() {
                a.retain(|t| t["scheme"] != scheme.as_str());
                if !v.is_empty() {
                    a.push(serde_json::json!({"scheme": scheme, "value": v}));
                }
            }
        }
    } else {
        let parts: Vec<&str> = rel.split('.').collect();
        let contact_like = [
            "editorial_responsible",
            "hosting_provider",
            "youth_protection_officer",
            "privacy_officer",
        ]
        .contains(&parts[0]);
        let mut cur = &mut doc;
        let (last, parents) = parts.split_last().ok_or_else(|| invalid("empty path"))?;
        let parents: Vec<&str> = if contact_like && parts.len() == 1 {
            vec![parts[0]]
        } else {
            parents.to_vec()
        };
        let last: &str = if contact_like && parts.len() == 1 {
            "name"
        } else {
            last
        };
        for p in parents {
            let o = cur.as_object_mut().ok_or_else(|| invalid("path"))?;
            let default = if p == "operator" {
                serde_json::json!({"name": ""})
            } else {
                Value::Object(serde_json::Map::new())
            };
            cur = o.entry(p).or_insert(default);
        }
        let o = cur.as_object_mut().ok_or_else(|| invalid("path"))?;
        let list = matches!(last, "legal_representatives" | "data_locations");
        if v.is_empty() {
            o.remove(last);
        } else if list {
            let items: Vec<Value> = v
                .split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    Value::String(if last == "data_locations" {
                        s.to_ascii_uppercase()
                    } else {
                        s.to_owned()
                    })
                })
                .collect();
            o.insert(last.to_owned(), Value::Array(items));
        } else {
            o.insert(last.to_owned(), Value::String(v.to_owned()));
        }
    }
    let out: Legal = serde_json::from_value(doc).map_err(|e| invalid(e.to_string()))?;
    if path == "legal.data_locations"
        && out
            .data_locations
            .iter()
            .flatten()
            .any(|c| !fsip_protocol::markets::is_country(c))
    {
        return Err(invalid("countries as two letters, e.g. DE, IE").with("field", "value"));
    }
    Ok(out)
}

fn conditions(
    p: &fsip_cli::project::Project,
    meta: &MarketsMeta,
    business: bool,
    items: &[Item],
) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = meta.conditions.iter().cloned().collect();
    // Derivable from the project: ratings on (Community), news feeds, deal alerts.
    if fsip_cli::feedback::load(p)
        .ok()
        .flatten()
        .is_some_and(|f| f.rating.is_some())
    {
        set.insert("feedback_reviews".into());
    }
    for i in items
        .iter()
        .filter(|i| i.entry.kind == fsip_protocol::ContentKind::Feed)
    {
        set.insert("news_feed".into());
        let posts = fsip_cli::news::load(p, &i.entry.id)
            .map(|f| f.posts)
            .unwrap_or_default();
        if posts.iter().any(|x| {
            x.head.kind == fsip_protocol::news::PostType::Sale
                && x.head.notify == Some(fsip_protocol::news::Notify::Alert)
        }) {
            set.insert("news_sale_alerts".into());
        }
    }
    if business {
        set.insert("commercial".into());
    }
    let sells = items.iter().any(|i| {
        i.entry.access == fsip_protocol::ItemAccess::Purchase
            || i.offers.as_ref().is_some_and(|o| !o.is_empty())
            || i.external_purchase_url.is_some()
    });
    if sells {
        for c in [
            "consumer_offer",
            "digital_content_immediate",
            "withdrawal_right_exists",
        ] {
            set.insert(c.into());
        }
    }
    if items
        .iter()
        .any(|i| i.entry.kind == fsip_protocol::ContentKind::App)
    {
        set.insert("kind_app".into());
    }
    set
}

fn rule_for(code: &str, restriction: &str) -> MarketRule {
    let mut r = MarketRule {
        regions: vec![code.to_owned()],
        ..MarketRule::default()
    };
    match restriction {
        "free" => {
            r.allow = Some(MarketAllow {
                price: Some("free".into()),
                ..MarketAllow::default()
            });
        }
        "documents" => {
            r.allow = Some(MarketAllow {
                kinds: Some(vec!["document".into()]),
                ..MarketAllow::default()
            });
        }
        "demos" => {
            r.allow = Some(MarketAllow {
                editions: Some(vec!["demo".into()]),
                ..MarketAllow::default()
            });
        }
        _ => r.sell = Some(false),
    }
    r
}

/// Writes `legal.json` and `markets.json` from the wizard state.
fn apply(p: &fsip_cli::project::Project, meta: &MarketsMeta) -> Result<()> {
    let set = fsip_profiles::bundled().map_err(|e| StudioError::new("profiles", e.to_string()))?;
    let mut legal = crate::project::legal_of(p);
    let profiles: Vec<fsip_protocol::server_manifest::DeclaredProfile> = meta
        .countries
        .iter()
        .filter(|c| c.mode == "profile")
        .map(|c| fsip_protocol::server_manifest::DeclaredProfile {
            code: c.code.clone(),
            version: set.resolve(&c.code).map(|x| x.version().to_owned()),
        })
        .collect();
    legal.profiles = (!profiles.is_empty()).then_some(profiles);
    let unlocked: Vec<String> = meta.unlocks.iter().map(|u| u.code.clone()).collect();
    let mut exclude: Vec<String> = legal
        .markets_exclude
        .clone()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| !unlocked.contains(c))
        .collect();
    for h in HIGH_RISK {
        if !unlocked.iter().any(|u| u == h) && !exclude.iter().any(|e| e == h) {
            exclude.push(h.to_owned());
        }
    }
    legal.markets_exclude = Some(exclude);
    fsip_cli::fsutil::write_json_pretty(&p.legal_path(), &legal)?;
    let rules: Vec<MarketRule> = meta
        .countries
        .iter()
        .filter(|c| c.mode == "restricted")
        .map(|c| rule_for(&c.code, c.restriction.as_deref().unwrap_or("show_only")))
        .collect();
    let block = MarketsBlock {
        rules: (!rules.is_empty()).then_some(rules),
        unlocked: (!unlocked.is_empty()).then_some(unlocked),
    };
    if block == MarketsBlock::default() {
        let _ = std::fs::remove_file(p.markets_path());
    } else {
        fsip_cli::fsutil::write_json_pretty(&p.markets_path(), &block)?;
    }
    Ok(())
}

fn items_of(p: &fsip_cli::project::Project) -> Vec<Item> {
    p.item_ids()
        .unwrap_or_default()
        .iter()
        .filter_map(|id| fsip_cli::fsutil::read_json::<Item>(&p.item_path(id)).ok())
        .collect()
}

/// Checklist of a country.
fn detail_of(
    p: &fsip_cli::project::Project,
    meta: &MarketsMeta,
    business: bool,
    code: &str,
) -> Result<CountryDetail> {
    let set = fsip_profiles::bundled().map_err(|e| StudioError::new("profiles", e.to_string()))?;
    let prof = set
        .resolve(code)
        .filter(|x| x.code() == code)
        .ok_or_else(|| invalid(format!("no profile for {code}")))?;
    let langs = vec!["en".to_owned(), "de".to_owned()];
    let items = items_of(p);
    let conds = conditions(p, meta, business, &items);
    let legal = crate::project::legal_of(p);
    let doc = serde_json::json!({"legal": serde_json::to_value(&legal).unwrap_or(Value::Null)});
    let field = |f: &String| FieldState {
        path: f.clone(),
        present: fsip_profiles::field_present(&doc, f),
        editable: editable(f),
        value: current_value(&doc, f),
    };
    let checklist: Vec<CheckItem> = prof
        .rules()
        .into_iter()
        .filter(|r| r.actor == "operator" || r.fields.iter().any(|f| f.starts_with("legal.")))
        .map(|r| {
            let applies = fsip_profiles::conditions_hold(r.when.as_deref(), &conds);
            let fields: Vec<FieldState> = r
                .fields
                .iter()
                .filter(|f| f.starts_with("legal."))
                .map(field)
                .collect();
            let status = if !applies {
                "na"
            } else if fields.is_empty() {
                "todo"
            } else if fields.iter().all(|f| f.present) {
                "ok"
            } else {
                "missing"
            };
            let mut sources: Vec<fsip_profiles::SourceInfo> = r
                .hint
                .as_ref()
                .map(|h| h.learn_more.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| r.sources.clone())
                .iter()
                .filter_map(|s| prof.source_info(s))
                .filter(|s| s.url.starts_with("https://"))
                .collect();
            let official_first = sources.first().is_some_and(|s| s.official);
            sources.sort_by_key(|s| !s.official);
            CheckItem {
                hint: r
                    .hint
                    .as_ref()
                    .map(|h| h.shown(official_first))
                    .unwrap_or_default(),
                do_text: r
                    .hint
                    .as_ref()
                    .and_then(|h| h.do_text.clone())
                    .unwrap_or_default(),
                go: r.hint.as_ref().and_then(|h| h.go.clone()),
                pending: r.hint.as_ref().is_some_and(|h| h.source_pending),
                sources,
                text: r.text_in(&langs),
                source: r
                    .sources
                    .first()
                    .and_then(|s| prof.source(s))
                    .map(|(t, u, _)| (t, u)),
                id: r.id,
                level: r.level,
                status: status.into(),
                basis: r.basis,
                confidence: r.confidence,
                fields,
            }
        })
        .collect();
    let mut missing_fields: Vec<FieldState> = prof
        .required_fields()
        .into_iter()
        .filter(|f| f.level == "must" && f.field.starts_with("legal."))
        .filter(|f| fsip_profiles::conditions_hold(f.when.as_deref(), &conds))
        .map(|f| field(&f.field))
        .filter(|f| !f.present)
        .collect();
    for c in &checklist {
        if c.status == "missing" && c.level == "must" {
            for f in c.fields.iter().filter(|f| !f.present) {
                if !missing_fields.iter().any(|m| m.path == f.path) {
                    missing_fields.push(f.clone());
                }
            }
        }
    }
    let questions = prof
        .checklist()
        .into_iter()
        .map(|q| QuestionView {
            ask: q
                .ask
                .get("en")
                .or_else(|| q.ask.get("de"))
                .cloned()
                .unwrap_or_default(),
            yes: q.sets.as_ref().is_some_and(|s| meta.conditions.contains(s)),
            id: q.id,
            sets: q.sets,
        })
        .collect();
    let hr = prof.high_risk(&langs);
    let row = row_of(meta, &prof, missing_fields.len());
    Ok(CountryDetail {
        row,
        version: prof.version().into(),
        as_of: prof.as_of().into(),
        review_by: prof.review_by().into(),
        status: prof.status().into(),
        questions,
        checklist,
        missing_fields,
        high_risk_notice: hr
            .as_ref()
            .and_then(|h| h.notice.as_ref().map(|n| n.text.clone())),
        regimes: hr.map(|h| h.regimes).unwrap_or_default(),
        unlock: meta.unlocks.iter().find(|u| u.code == code).cloned(),
    })
}

fn row_of(meta: &MarketsMeta, prof: &fsip_profiles::Profile, missing: usize) -> CountryRow {
    let code = prof.code().to_owned();
    let choice = meta.countries.iter().find(|c| c.code == code);
    let high = fsip_protocol::markets::is_high_risk(&code) || prof.risk_level() == "high";
    let unlocked = meta.unlocks.iter().any(|u| u.code == code);
    CountryRow {
        name: prof.name(&["en".to_owned()]),
        risk_level: prof.risk_level().into(),
        mode: match choice {
            _ if high && !unlocked => "locked".into(),
            Some(c) => c.mode.clone(),
            None => "off".into(),
        },
        restriction: choice.and_then(|c| c.restriction.clone()),
        missing,
        code,
    }
}

impl Studio {
    /// Wizard overview.
    pub async fn markets(&self) -> Result<MarketsView> {
        self.with(|o| {
            let set = match fsip_profiles::bundled() {
                Ok(s) => s,
                Err(e) => {
                    return Ok(MarketsView {
                        countries: vec![],
                        bundle: String::new(),
                        error: Some(e.to_string()),
                        demo_items: 0,
                        document_items: 0,
                        free_items: 0,
                    });
                }
            };
            let meta = &o.meta.markets;
            let mut countries = Vec::new();
            for code in set.codes() {
                let d = detail_of(&o.p, meta, o.meta.business, &code)?;
                countries.push(d.row);
            }
            // Order: EU first, then alphabetical by name, high risk last.
            countries.sort_by_key(|c| (c.mode == "locked", c.code != "EU", c.name.clone()));
            let items = items_of(&o.p);
            Ok(MarketsView {
                countries,
                bundle: set.index().bundle.clone(),
                error: None,
                demo_items: items.iter().filter(|i| i.entry.is_demo()).count(),
                document_items: items
                    .iter()
                    .filter(|i| i.entry.kind == fsip_protocol::ContentKind::Document)
                    .count(),
                free_items: items
                    .iter()
                    .filter(|i| i.entry.access == fsip_protocol::ItemAccess::Free)
                    .count(),
            })
        })
        .await
    }

    /// Checklist and questions of a country.
    pub async fn market(&self, code: &str) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        self.with(|o| detail_of(&o.p, &o.meta.markets, o.meta.business, &code))
            .await
    }

    /// Set a country: `off`, `profile` or `restricted` with a restriction.
    pub async fn set_market(
        &self,
        code: &str,
        mode: &str,
        restriction: Option<String>,
    ) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        self.with(|o| {
            let set = fsip_profiles::bundled()
                .map_err(|e| StudioError::new("profiles", e.to_string()))?;
            if set.raw(&code).is_none() {
                return Err(invalid(format!("no profile for {code}")));
            }
            let high = fsip_protocol::markets::is_high_risk(&code);
            if high && mode != "off" && !o.meta.markets.unlocks.iter().any(|u| u.code == code) {
                return Err(StudioError::new(
                    "high_risk_locked",
                    format!("{code} is locked until you confirm the sanctions notice"),
                ));
            }
            // Check first, then change (no half-done state on errors).
            let choice = match mode {
                "off" => None,
                "profile" => Some(CountryChoice {
                    code: code.clone(),
                    mode: "profile".into(),
                    restriction: None,
                }),
                "restricted" => {
                    let r = restriction.unwrap_or_else(|| "show_only".into());
                    if !RESTRICTIONS.contains(&r.as_str()) {
                        return Err(invalid("restriction").with("field", "restriction"));
                    }
                    Some(CountryChoice {
                        code: code.clone(),
                        mode: "restricted".into(),
                        restriction: Some(r),
                    })
                }
                _ => return Err(invalid("mode").with("field", "mode")),
            };
            let mut next = o.meta.markets.clone();
            next.countries.retain(|c| c.code != code);
            next.countries.extend(choice);
            next.countries.sort_by(|a, b| a.code.cmp(&b.code));
            apply(&o.p, &next)?;
            o.meta.markets = next;
            o.save_meta()?;
            detail_of(&o.p, &o.meta.markets, o.meta.business, &code)
        })
        .await
    }

    /// Answer a question (sets or clears a condition).
    pub async fn answer_market_question(
        &self,
        code: &str,
        condition: &str,
        yes: bool,
    ) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        let cond = condition.trim().to_owned();
        if cond.is_empty() || !cond.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(invalid("condition"));
        }
        self.with(|o| {
            let c = &mut o.meta.markets.conditions;
            c.retain(|x| x != &cond);
            if yes {
                c.push(cond.clone());
                c.sort();
            }
            o.save_meta()?;
            detail_of(&o.p, &o.meta.markets, o.meta.business, &code)
        })
        .await
    }

    /// Enter a required detail from the checklist.
    pub async fn set_market_field(
        &self,
        code: &str,
        path: &str,
        value: &str,
    ) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        self.with(|o| {
            let legal = set_legal_field(&crate::project::legal_of(&o.p), path, value)?;
            fsip_cli::fsutil::write_json_pretty(&o.p.legal_path(), &legal)?;
            detail_of(&o.p, &o.meta.markets, o.meta.business, &code)
        })
        .await
    }

    /// Unlock a high-risk country: only with a name and explicit confirmation of the
    /// sanctions notice. No assessment of whether delivery is allowed. With a
    /// connected server the confirmation goes to the audit log; otherwise it is added
    /// at the next publish.
    pub async fn unlock_high_risk(
        &self,
        code: &str,
        name: &str,
        confirmed: bool,
    ) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        let name = name.trim().to_owned();
        if !confirmed {
            return Err(invalid("confirm the notice first").with("field", "confirm"));
        }
        if name.chars().count() < 2 || name.chars().count() > 80 {
            return Err(invalid("your name").with("field", "name"));
        }
        if !fsip_protocol::markets::is_high_risk(&code) {
            return Err(invalid(format!("{code} is not a high-risk country")));
        }
        let version = fsip_profiles::bundled()
            .ok()
            .and_then(|s| s.resolve(&code))
            .map(|p| p.version().to_owned())
            .unwrap_or_else(|| "–".into());
        self.with(|o| {
            let mut next = o.meta.markets.clone();
            next.unlocks.retain(|u| u.code != code);
            next.unlocks.push(HighRiskAck {
                code: code.clone(),
                name: name.clone(),
                at: fsip_protocol::UtcTime::now_system().to_string(),
                profile_version: version.clone(),
                logged: false,
            });
            apply(&o.p, &next)?;
            o.meta.markets = next;
            o.save_meta()
        })
        .await?;
        self.log_unlocks().await;
        self.market(&code).await
    }

    /// Revoke an unlock (country locked again).
    pub async fn lock_high_risk(&self, code: &str) -> Result<CountryDetail> {
        let code = code.trim().to_ascii_uppercase();
        self.with(|o| {
            let mut next = o.meta.markets.clone();
            next.unlocks.retain(|u| u.code != code);
            next.countries.retain(|c| c.code != code);
            apply(&o.p, &next)?;
            o.meta.markets = next;
            o.save_meta()
        })
        .await?;
        if let Ok(c) = self.client().await {
            let _ = c
                .acknowledge_market(&fsip_admin::proto::MarketAcknowledge {
                    code: code.clone(),
                    name: "Studio".into(),
                    action: "lock".into(),
                    profile_version: None,
                })
                .await;
        }
        self.market(&code).await
    }

    /// Records confirmations not yet logged in the server's audit log
    /// (without a connection the local note remains).
    pub async fn log_unlocks(&self) {
        let pending: Vec<HighRiskAck> = self
            .with(|o| {
                Ok(o.meta
                    .markets
                    .unlocks
                    .iter()
                    .filter(|u| !u.logged)
                    .cloned()
                    .collect())
            })
            .await
            .unwrap_or_default();
        if pending.is_empty() {
            return;
        }
        let Ok(client) = self.client().await else {
            return;
        };
        for u in pending {
            let ok = client
                .acknowledge_market(&fsip_admin::proto::MarketAcknowledge {
                    code: u.code.clone(),
                    name: u.name.clone(),
                    action: "unlock".into(),
                    profile_version: Some(u.profile_version.clone()),
                })
                .await
                .is_ok();
            if ok {
                let _ = self
                    .with(|o| {
                        if let Some(x) =
                            o.meta.markets.unlocks.iter_mut().find(|x| x.code == u.code)
                        {
                            x.logged = true;
                        }
                        o.save_meta()
                    })
                    .await;
            }
        }
    }
}

/// Pre-publish checks (for `publish.rs`): declared profiles (`must`
/// blocks, `should` warns, `unclear` informs), market rules, high-risk countries.
/// Returns (level, code, detail).
pub fn publish_findings(
    p: &fsip_cli::project::Project,
    meta: &crate::ProjectMeta,
) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    let legal = crate::project::legal_of(p);
    let items = items_of(p);
    let conds = conditions(p, &meta.markets, meta.business, &items);
    let doc = serde_json::json!({"legal": serde_json::to_value(&legal).unwrap_or(Value::Null)});
    let set = fsip_profiles::bundled().ok();
    for d in legal.profiles.iter().flatten() {
        let Some(prof) = set.and_then(|s| s.resolve(&d.code)) else {
            out.push(("warn", "profile_unknown", d.code.clone()));
            continue;
        };
        let today: String = fsip_protocol::UtcTime::now_system()
            .to_string()
            .chars()
            .take(10)
            .collect();
        if prof.is_stale(&today) {
            out.push(("warn", "profile_stale", d.code.clone()));
        }
        for r in prof.rules() {
            if !fsip_profiles::conditions_hold(r.when.as_deref(), &conds) {
                continue;
            }
            let fields: Vec<&String> = r
                .fields
                .iter()
                .filter(|f| f.starts_with("legal."))
                .collect();
            if fields.is_empty() || fields.iter().all(|f| fsip_profiles::field_present(&doc, f)) {
                continue;
            }
            let level = match (r.level.as_str(), r.confidence.as_str()) {
                (_, "unclear") => "info",
                ("must", _) => "error",
                ("should", _) => "warn",
                _ => "info",
            };
            out.push((
                level,
                "profile_rule",
                format!("{} {} ({})", d.code, r.id, r.basis),
            ));
        }
    }
    let markets: Option<MarketsBlock> = fsip_cli::fsutil::read_json_opt(&p.markets_path())
        .ok()
        .flatten();
    if let Some(m) = &markets {
        for x in fsip_protocol::markets::validate_rules(m) {
            out.push(("error", "markets_invalid", x));
        }
        for u in m.unlocked.iter().flatten() {
            if !meta.markets.unlocks.iter().any(|a| &a.code == u) {
                out.push(("error", "high_risk_unacknowledged", u.clone()));
            }
        }
        for r in m.rules.iter().flatten() {
            let demos = r
                .allow
                .as_ref()
                .and_then(|a| a.editions.as_ref())
                .is_some_and(|e| e.iter().any(|x| x == "demo"));
            if demos && !items.iter().any(|i| i.entry.is_demo()) {
                out.push(("warn", "no_demo_items", r.regions.join(", ")));
            }
        }
    }
    for i in &items {
        for c in i.entry.markets.iter().flatten() {
            if fsip_protocol::markets::is_high_risk(c)
                && !meta.markets.unlocks.iter().any(|u| &u.code == c)
            {
                out.push((
                    "warn",
                    "item_high_risk_market",
                    format!("{} {c}", i.entry.id),
                ));
            }
        }
        if let Some(full) = &i.entry.demo_of {
            if !items.iter().any(|x| &x.entry.id == full) {
                out.push((
                    "warn",
                    "demo_of_unknown",
                    format!("{} → {full}", i.entry.id),
                ));
            }
        }
    }
    out
}
