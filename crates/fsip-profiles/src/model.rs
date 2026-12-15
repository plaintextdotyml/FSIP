//! A resolved country profile (`country@1`, inheritance already applied) and its
//! evaluation. The profile is kept as JSON (unknown fields are not
//! lost); the accessors below read only what client, Studio, CLI and server need.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Map, Value};

/// Lists merged by `id` during inheritance.
const BY_ID: [&str; 3] = ["rules", "checklist", "sources"];

/// One text per language (BCP 47): an object whose values are all strings.
fn is_text_map(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|m| !m.is_empty() && m.values().all(Value::is_string))
}

fn merge_by_id(base: &[Value], over: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = base.to_vec();
    for o in over {
        let id = o.get("id").and_then(Value::as_str);
        match id.and_then(|id| {
            out.iter()
                .position(|b| b.get("id").and_then(Value::as_str) == Some(id))
        }) {
            Some(i) => out[i] = merge(&out[i], o),
            None => out.push(o.clone()),
        }
    }
    out
}

/// Inheritance (change 2027-01-I, 4.1 item 9): the country's sections override
/// those of the base profile field by field (objects recursively); `rules`, `checklist` and `sources`
/// are merged by `id`. Per-language texts are replaced as a whole so that
/// a country never inherits another language's wording from the base profile.
pub fn merge(base: &Value, over: &Value) -> Value {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) if !is_text_map(over) => {
            let mut out: Map<String, Value> = b.clone();
            for (k, v) in o {
                let merged = match (out.get(k), v) {
                    (Some(Value::Array(ba)), Value::Array(oa)) if BY_ID.contains(&k.as_str()) => {
                        Value::Array(merge_by_id(ba, oa))
                    }
                    (Some(bv), _) => merge(bv, v),
                    (None, _) => v.clone(),
                };
                out.insert(k.clone(), merged);
            }
            Value::Object(out)
        }
        _ => over.clone(),
    }
}

/// A text with the language it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Label {
    /// Text.
    pub text: String,
    /// Language (BCP 47).
    pub lang: String,
}

/// Button texts of a flow (withdrawal, cancellation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FunctionLabels {
    /// `must`, `should`, `may`.
    pub level: String,
    /// First step ("Vertrag widerrufen", "Verträge hier kündigen").
    pub label: Option<Label>,
    /// Confirmation ("Widerruf bestätigen", "jetzt kündigen").
    pub confirm_label: Option<Label>,
    /// Two steps required.
    pub two_step: bool,
}

/// Right of withdrawal according to the profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Withdrawal {
    /// `true`, `false` or `unclear` (as text).
    pub right: String,
    /// Period in days.
    pub period_days: Option<u32>,
    /// Kind of consent to the right expiring for digital content.
    pub waiver_consent_type: Option<String>,
    /// Withdrawal button.
    pub function: Option<FunctionLabels>,
}

/// License notice (California, § 17500.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LicenseDisclosure {
    /// Subdivisions where it applies (`US-CA`).
    pub regions: Vec<String>,
    /// Kind of consent (`license_not_ownership`).
    pub consent_type: String,
    /// Text.
    pub text: Option<Label>,
}

/// A rule of the profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rule {
    /// ID (`de.imprint`).
    pub id: String,
    /// Area (`operator_identity`, `price`, …).
    pub area: String,
    /// `must`, `should`, `may`.
    pub level: String,
    /// Who has to act (`operator`, `client`, `server` …).
    pub actor: String,
    /// `none`, `show`, `warn`, `filter`, `block_feature`, `block_purchase`.
    pub client_action: String,
    /// Condition (word from the wizard).
    pub when: Option<String>,
    /// Affected fields (`legal.operator.name`).
    pub fields: Vec<String>,
    /// Only in these subdivisions.
    pub regions: Vec<String>,
    /// `sure`, `likely`, `unclear`.
    pub confidence: String,
    /// Legal basis.
    pub basis: String,
    /// Text per language.
    pub text: BTreeMap<String, String>,
    /// Sources (IDs).
    pub sources: Vec<String>,
    /// Operator hint (appendix B4, change 2027-01-J).
    pub hint: Option<Hint>,
}

/// Operator hint: one English sentence in a fixed pattern, an action in the
/// tool and sources (the first one official). Not legal advice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hint {
    /// Sentence (to be shown unchanged).
    pub en: String,
    /// What to do in the tool.
    pub do_text: Option<String>,
    /// Field or view for "Fix".
    pub go: Option<String>,
    /// Source IDs (1–3).
    pub learn_more: Vec<String>,
    /// Official reference not yet established.
    pub source_pending: bool,
}

impl Hint {
    /// Sentence for display: without an established official source only in the form
    /// "check whether" (appendix B4 "Hints" item 3).
    pub fn shown(&self, official_first: bool) -> String {
        if official_first || self.en.contains("check whether") {
            return self.en.clone();
        }
        for (from, to) in [
            (", you need ", ", check whether you need "),
            (", you should ", ", check whether you should "),
        ] {
            if self.en.contains(from) {
                return self.en.replacen(from, to, 1);
            }
        }
        self.en.clone()
    }
}

/// A source of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceInfo {
    /// ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// URL (`https`).
    pub url: String,
    /// Official (law gazette, official collection, authority).
    pub official: bool,
    /// Publisher.
    pub publisher: String,
    /// Language.
    pub lang: String,
    /// Retrieved during research.
    pub checked: bool,
}

impl Rule {
    /// May the rule block a purchase? Only `must` with `block_purchase`, never with
    /// `confidence: "unclear"` (4.1 item 7).
    pub fn may_block(&self) -> bool {
        self.level == "must"
            && self.client_action == "block_purchase"
            && self.confidence != "unclear"
    }

    /// Text in the first matching language.
    pub fn text_in(&self, langs: &[String]) -> String {
        pick(&self.text, langs, &[])
            .map(|l| l.text)
            .unwrap_or_else(|| self.id.clone())
    }
}

/// A wizard question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    /// ID.
    pub id: String,
    /// Question per language.
    pub ask: BTreeMap<String, String>,
    /// Condition that a "yes" sets.
    pub sets: Option<String>,
    /// Fields to ask for on "yes".
    pub fields: Vec<String>,
    /// No sale without an answer.
    pub blocking: bool,
}

/// A mandatory operator detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequiredField {
    /// Path (`legal.operator.phone`, `legal.operator.tax_ids[scheme=eu_vat]`).
    pub field: String,
    /// `must`, `should`, `may`.
    pub level: String,
    /// Condition.
    pub when: Option<String>,
    /// Hint (profile text, mostly German).
    pub note: Option<String>,
}

/// High-risk details (RU).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighRisk {
    /// Excluded by default.
    pub default_excluded: bool,
    /// Unlock only after the operator confirms.
    pub requires_acknowledgement: bool,
    /// Warning text.
    pub notice: Option<Label>,
    /// Regime (EU, UK, USA …).
    pub regimes: Vec<String>,
}

/// Seller tax ID according to the profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaxIdSpec {
    /// Schema (`eu_vat`, `jp_invoice`).
    pub scheme: String,
    /// Label.
    pub label: Option<Label>,
    /// Pattern (regular expression).
    pub pattern: Option<String>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn text_map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn lang_matches(tag: &str, want: &str) -> bool {
    let base = |s: &str| {
        s.split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    tag.eq_ignore_ascii_case(want) || base(tag) == base(want)
}

/// Picks a text: first one of `langs`, then one of the `fallback` languages, otherwise
/// the first entry.
fn pick(map: &BTreeMap<String, String>, langs: &[String], fallback: &[String]) -> Option<Label> {
    for want in langs.iter().chain(fallback) {
        if let Some((k, v)) = map.iter().find(|(k, _)| lang_matches(k, want)) {
            return Some(Label {
                text: v.clone(),
                lang: k.clone(),
            });
        }
    }
    map.iter().next().map(|(k, v)| Label {
        text: v.clone(),
        lang: k.clone(),
    })
}

/// A resolved profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    raw: Value,
}

impl Profile {
    /// From an already merged JSON value.
    pub fn from_value(raw: Value) -> Self {
        Self { raw }
    }

    /// The profile's JSON (after inheritance).
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    fn at(&self, path: &[&str]) -> Option<&Value> {
        path.iter().try_fold(&self.raw, |v, k| v.get(*k))
    }

    fn str_at(&self, path: &[&str]) -> &str {
        self.at(path).and_then(Value::as_str).unwrap_or("")
    }

    /// Country code (`DE`, `EU`).
    pub fn code(&self) -> &str {
        self.str_at(&["code"])
    }

    /// Version.
    pub fn version(&self) -> &str {
        self.str_at(&["version"])
    }

    /// Legal status date (`YYYY-MM-DD`).
    pub fn as_of(&self) -> &str {
        self.str_at(&["as_of"])
    }

    /// Outdated after (`YYYY-MM-DD`).
    pub fn review_by(&self) -> &str {
        self.str_at(&["review_by"])
    }

    /// `draft`, `reviewed`, `published`, `withdrawn`.
    pub fn status(&self) -> &str {
        self.str_at(&["status"])
    }

    /// `normal`, `elevated`, `high`.
    pub fn risk_level(&self) -> &str {
        self.str_at(&["risk_level"])
    }

    /// Is `review_by` before `today` (`YYYY-MM-DD`)? Then `block_purchase` only counts as
    /// a warning (4.1 item 6).
    pub fn is_stale(&self, today: &str) -> bool {
        let r = self.review_by();
        r.len() == 10 && today.len() >= 10 && r < &today[..10]
    }

    /// Name in the first matching language.
    pub fn name(&self, langs: &[String]) -> String {
        pick(&text_map(self.at(&["name"])), langs, &[])
            .map(|l| l.text)
            .unwrap_or_else(|| self.code().to_owned())
    }

    /// The profile's "not legal advice" notice.
    pub fn disclaimer(&self, langs: &[String]) -> Option<Label> {
        pick(&text_map(self.at(&["disclaimer"])), langs, &[])
    }

    /// Languages the country requires or practically expects (`languages.required`).
    pub fn required_languages(&self) -> Vec<String> {
        strings(self.at(&["languages", "required"]))
    }

    /// Is the language mandatory (`languages.level: "must"`)?
    pub fn languages_must(&self) -> bool {
        self.str_at(&["languages", "level"]) == "must"
    }

    /// Text in the UI language, otherwise in the country's language, otherwise the first.
    pub fn text(&self, v: Option<&Value>, langs: &[String]) -> Option<Label> {
        pick(&text_map(v), langs, &self.required_languages())
    }

    /// Statutory text (buttons): in the UI language if the profile has it
    /// there; otherwise in the profile's country language. The client never makes up
    /// its own text (4.3 item 1).
    pub fn statutory(&self, v: Option<&Value>, langs: &[String]) -> Option<Label> {
        self.text(v, langs)
    }

    /// Button text for `confirm_label` (`order_with_obligation_to_pay` …).
    pub fn confirm_label(&self, kind: &str, langs: &[String]) -> Option<Label> {
        self.statutory(self.at(&["purchase", "confirm_labels", kind]), langs)
    }

    /// Is the button text prescribed by law?
    pub fn label_statutory(&self) -> bool {
        self.at(&["purchase", "label_statutory"])
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    fn function_labels(&self, base: &[&str], langs: &[String]) -> Option<FunctionLabels> {
        let f = self.at(base)?;
        let level = f.get("level").and_then(Value::as_str).unwrap_or("may");
        Some(FunctionLabels {
            level: level.to_owned(),
            label: self.statutory(f.get("label"), langs),
            confirm_label: self.statutory(f.get("confirm_label"), langs),
            two_step: f.get("two_step").and_then(Value::as_bool).unwrap_or(false)
                || f.get("confirm_label").is_some(),
        })
    }

    /// Right of withdrawal and withdrawal button.
    pub fn withdrawal(&self, langs: &[String]) -> Withdrawal {
        let w = self.at(&["purchase", "withdrawal"]);
        let right = match w.and_then(|w| w.get("right")) {
            Some(Value::Bool(b)) => b.to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => "false".to_owned(),
        };
        Withdrawal {
            right,
            period_days: w
                .and_then(|w| w.get("period_days"))
                .and_then(Value::as_u64)
                .and_then(|d| u32::try_from(d).ok()),
            waiver_consent_type: w
                .and_then(|w| w.get("digital_content_waiver"))
                .filter(|d| d.get("allowed").and_then(Value::as_bool) != Some(false))
                .and_then(|d| d.get("consent_type"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            function: self
                .function_labels(&["purchase", "withdrawal", "withdrawal_function"], langs),
        }
    }

    /// Is there definitely a right of withdrawal?
    pub fn withdrawal_right(&self) -> bool {
        self.at(&["purchase", "withdrawal", "right"])
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Cancellation button for subscriptions.
    pub fn cancel_function(&self, langs: &[String]) -> Option<FunctionLabels> {
        self.function_labels(&["subscription", "cancel_function"], langs)
    }

    /// Price type for consumers: `gross` or `net_plus_tax_at_checkout`.
    pub fn consumer_price(&self) -> &str {
        match self.str_at(&["tax", "consumer_price"]) {
            "" => "gross",
            s => s,
        }
    }

    /// Are prices shown without tax (USA, Canada)?
    pub fn net_prices(&self) -> bool {
        self.consumer_price() == "net_plus_tax_at_checkout"
    }

    /// Note on included tax ("inkl. MwSt.", "税込").
    pub fn tax_included_note(&self, langs: &[String]) -> Option<Label> {
        self.text(self.at(&["tax", "tax_included_note"]), langs)
    }

    /// Name of the tax ("Sales tax", "MwSt.").
    pub fn tax_name(&self, langs: &[String]) -> Option<Label> {
        self.text(self.at(&["tax", "name"]), langs)
    }

    /// What the client collects for tax (`country`, `region`, `postal_code`).
    pub fn client_collects(&self) -> Vec<String> {
        let v = strings(self.at(&["tax", "client_collects"]));
        if v.is_empty() {
            vec!["country".into()]
        } else {
            v
        }
    }

    /// Seller tax ID according to the profile.
    pub fn seller_tax_id(&self, langs: &[String]) -> Option<TaxIdSpec> {
        let t = self.at(&["tax", "seller_tax_id"])?;
        Some(TaxIdSpec {
            scheme: t.get("scheme").and_then(Value::as_str)?.to_owned(),
            label: self.text(t.get("label"), langs),
            pattern: t.get("pattern").and_then(Value::as_str).map(str::to_owned),
        })
    }

    /// California license notice (or similar notices of other profiles).
    pub fn license_disclosure(&self, langs: &[String]) -> Option<LicenseDisclosure> {
        let d = self.at(&["purchase", "license_disclosure"])?;
        Some(LicenseDisclosure {
            regions: strings(d.get("regions")),
            consent_type: d
                .get("consent_type")
                .and_then(Value::as_str)
                .unwrap_or("license_not_ownership")
                .to_owned(),
            text: self.text(d.get("text"), langs),
        })
    }

    /// Systems with priority (DE: USK, FSK).
    pub fn preferred_systems(&self) -> Vec<String> {
        strings(self.at(&["age_ratings", "preferred_systems"]))
    }

    /// Treat `unrated` as this age (DE: 18).
    pub fn unrated_min_age(&self) -> Option<u8> {
        self.at(&["age_ratings", "unrated_min_age"])
            .and_then(Value::as_u64)
            .and_then(|a| u8::try_from(a).ok())
    }

    /// Age rating visible without clicking (`prominent_without_click`).
    pub fn rating_prominent(&self) -> bool {
        self.str_at(&["age_ratings", "display"]) == "prominent_without_click"
    }

    /// Age of consent for data processing.
    pub fn digital_consent_age(&self) -> Option<u8> {
        self.at(&["age_ratings", "digital_consent_age"])
            .and_then(Value::as_u64)
            .and_then(|a| u8::try_from(a).ok())
    }

    /// Does the country need a subdivision (`US-CA`, `CA-QC`)?
    pub fn subdivision_required(&self) -> bool {
        self.at(&["subdivision_required"])
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// All rules (after inheritance).
    pub fn rules(&self) -> Vec<Rule> {
        self.at(&["rules"])
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                        Rule {
                            id: s("id"),
                            area: s("area"),
                            level: s("level"),
                            actor: s("actor"),
                            client_action: s("client_action"),
                            when: r.get("when").and_then(Value::as_str).map(str::to_owned),
                            fields: strings(r.get("fields")),
                            regions: strings(r.get("regions")),
                            confidence: s("confidence"),
                            basis: s("basis"),
                            text: text_map(r.get("text")),
                            sources: strings(r.get("sources")),
                            hint: r.get("hint").and_then(|h| {
                                Some(Hint {
                                    en: h.get("en")?.as_str()?.to_owned(),
                                    do_text: h
                                        .get("do")
                                        .and_then(|d| d.get("en"))
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    go: h.get("go").and_then(Value::as_str).map(str::to_owned),
                                    learn_more: strings(h.get("learn_more")),
                                    source_pending: h
                                        .get("source_pending")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                })
                            }),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Wizard questions.
    pub fn checklist(&self) -> Vec<Question> {
        self.at(&["checklist"])
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|q| Question {
                        id: q.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
                        ask: text_map(q.get("ask")),
                        sets: q.get("sets").and_then(Value::as_str).map(str::to_owned),
                        fields: strings(q.get("fields")),
                        blocking: q.get("blocking").and_then(Value::as_bool).unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Mandatory operator details.
    pub fn required_fields(&self) -> Vec<RequiredField> {
        self.at(&["operator", "required_fields"])
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|f| RequiredField {
                        field: f
                            .get("field")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        level: f
                            .get("level")
                            .and_then(Value::as_str)
                            .unwrap_or("may")
                            .to_owned(),
                        when: f.get("when").and_then(Value::as_str).map(str::to_owned),
                        note: f.get("note").and_then(Value::as_str).map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// High-risk details (only `risk_level: "high"`).
    pub fn high_risk(&self, langs: &[String]) -> Option<HighRisk> {
        let h = self.at(&["high_risk"])?;
        Some(HighRisk {
            default_excluded: h
                .get("default_excluded")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            requires_acknowledgement: h
                .get("requires_operator_acknowledgement")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            notice: pick(&text_map(h.get("notice")), langs, &[]),
            regimes: {
                let mut v: Vec<String> = Vec::new();
                for r in h
                    .get("sanctions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.get("regime").and_then(Value::as_str))
                {
                    // Only jurisdictions (EU, UK, US), no catch-alls like "payments".
                    if r.bytes().all(|b| b.is_ascii_uppercase())
                        && !v.iter().any(|x| x.eq_ignore_ascii_case(r))
                    {
                        v.push(r.to_owned());
                    }
                }
                v
            },
        })
    }

    /// Source by ID with all details (change 2027-01-J).
    pub fn source_info(&self, id: &str) -> Option<SourceInfo> {
        let s = self
            .at(&["sources"])?
            .as_array()?
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(id))?;
        let t = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        Some(SourceInfo {
            id: id.to_owned(),
            title: t("title"),
            url: t("url"),
            official: s.get("official").and_then(Value::as_bool).unwrap_or(false),
            publisher: t("publisher"),
            lang: t("lang"),
            checked: s.get("checked").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    /// Date of the details (`as_of`) and date of the next review (`review_by`).
    pub fn dates(&self) -> (String, String) {
        let t = |k: &str| {
            self.at(&[k])
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        (t("as_of"), t("review_by"))
    }

    /// Checks the hints (appendix B4 "Hints for operators"): `(errors, warnings)`.
    /// Errors: missing hint, wrong pattern, length, forbidden words, unknown
    /// source, "official" on a host outside `official_hosts`. Warning: first
    /// source not official (then shown as "check whether").
    pub fn hint_findings(&self, official_hosts: &[String]) -> (Vec<String>, Vec<String>) {
        let mut err = Vec::new();
        let mut warn = Vec::new();
        for r in self.rules() {
            let Some(h) = &r.hint else {
                err.push(format!("{}: hint missing", r.id));
                continue;
            };
            for p in crate::validate::hint_sentence_problems(&h.en, &r.level, &r.confidence) {
                err.push(format!("{}: {p}", r.id));
            }
            if h.do_text.as_ref().is_some_and(|d| d.chars().count() > 160) {
                err.push(format!("{}: hint.do longer than 160", r.id));
            }
            if !(1..=3).contains(&h.learn_more.len()) {
                err.push(format!("{}: hint.learn_more needs 1 to 3 sources", r.id));
            }
            let mut first_official = false;
            for (i, id) in h.learn_more.iter().enumerate() {
                match self.source_info(id) {
                    None => err.push(format!("{}: source {id} unknown", r.id)),
                    Some(s) => {
                        let host = crate::validate::url_host(&s.url);
                        if s.official && !official_hosts.iter().any(|o| Some(o.as_str()) == host) {
                            err.push(format!(
                                "{}: source {id} marked official, host {} not in official_hosts",
                                r.id,
                                host.unwrap_or("?")
                            ));
                        }
                        if !s.url.starts_with("https://") {
                            err.push(format!("{}: source {id} not https", r.id));
                        }
                        if i == 0 {
                            first_official = s.official;
                        }
                    }
                }
            }
            if !first_official && r.confidence != "unclear" {
                warn.push(format!(
                    "{}: no official source yet{}",
                    r.id,
                    if h.source_pending {
                        " (source pending)"
                    } else {
                        ""
                    }
                ));
            }
        }
        (err, warn)
    }

    /// Source by ID: (title, URL, retrieved).
    pub fn source(&self, id: &str) -> Option<(String, String, bool)> {
        self.at(&["sources"])?
            .as_array()?
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(id))
            .map(|s| {
                (
                    s.get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    s.get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    s.get("checked").and_then(Value::as_bool).unwrap_or(false),
                )
            })
    }
}

/// Does condition `when` hold for the set conditions? Always true without a condition.
/// Compound words: `a_and_b`, `a_and_not_b`, `a_or_b`.
pub fn conditions_hold(when: Option<&str>, set: &BTreeSet<String>) -> bool {
    let Some(w) = when.filter(|w| !w.is_empty()) else {
        return true;
    };
    if set.contains(w) {
        return true;
    }
    if w.contains("_or_") {
        return w.split("_or_").any(|p| conditions_hold(Some(p), set));
    }
    if w.contains("_and_") {
        return w.split("_and_").all(|p| match p.strip_prefix("not_") {
            Some(n) => !set.contains(n),
            None => set.contains(p),
        });
    }
    false
}

fn non_empty(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    }
}

/// Is a field present? `doc` is `{"legal": …, "offer": …, "item": …}`. Paths like
/// `legal.operator.name` or `legal.operator.tax_ids[scheme=eu_vat|de_widnr]`.
pub fn field_present(doc: &Value, path: &str) -> bool {
    let mut cur: Vec<&Value> = vec![doc];
    for seg in path.split('.') {
        let (name, filter) = match seg.split_once('[') {
            Some((n, f)) => (n, f.strip_suffix(']')),
            None => (seg, None),
        };
        let mut next = Vec::new();
        for v in cur {
            let Some(x) = v.get(name) else { continue };
            match (filter, x) {
                (Some(f), Value::Array(items)) => {
                    let (k, vals) = f.split_once('=').unwrap_or((f, ""));
                    let vals: Vec<&str> = vals.split('|').collect();
                    next.extend(items.iter().filter(|i| {
                        i.get(k)
                            .and_then(Value::as_str)
                            .is_some_and(|s| vals.contains(&s))
                    }));
                }
                (Some(_), _) => {}
                (None, x) => next.push(x),
            }
        }
        cur = next;
    }
    cur.into_iter().any(non_empty)
}

/// Does a tax ID match the profile's pattern? Invalid patterns count as matching.
pub fn tax_id_matches(pattern: &str, value: &str) -> bool {
    regex::Regex::new(pattern).map_or(true, |r| r.is_match(value.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inheritance_by_field_and_by_id() {
        let base = json!({"purchase": {"confirm_labels": {"get_free": {"en": "Get for free"}},
            "withdrawal": {"right": true, "withdrawal_function": {"level": "must", "two_step": true}}},
            "rules": [{"id": "a", "level": "must"}, {"id": "b", "level": "should"}]});
        let over = json!({"purchase": {"confirm_labels": {"get_free": {"de": "Kostenlos erhalten"}},
            "withdrawal": {"withdrawal_function": {"label": {"de": "Vertrag widerrufen"}}}},
            "rules": [{"id": "b", "level": "must"}, {"id": "c", "level": "may"}]});
        let m = merge(&base, &over);
        // Per-language texts are replaced, not mixed.
        assert_eq!(
            m["purchase"]["confirm_labels"]["get_free"],
            json!({"de": "Kostenlos erhalten"})
        );
        // Objects recursively.
        assert_eq!(m["purchase"]["withdrawal"]["right"], json!(true));
        assert_eq!(
            m["purchase"]["withdrawal"]["withdrawal_function"]["two_step"],
            json!(true)
        );
        let ids: Vec<&str> = m["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(m["rules"][1]["level"], json!("must"));
    }

    #[test]
    fn fields_and_conditions() {
        let doc = json!({"legal": {"operator": {"name": "X", "email": " ", "tax_ids": [{"scheme": "de_widnr", "value": "DE1"}]}}});
        assert!(field_present(&doc, "legal.operator.name"));
        assert!(!field_present(&doc, "legal.operator.email"));
        assert!(!field_present(&doc, "legal.operator.address"));
        assert!(field_present(
            &doc,
            "legal.operator.tax_ids[scheme=eu_vat|de_widnr]"
        ));
        assert!(!field_present(
            &doc,
            "legal.operator.tax_ids[scheme=eu_vat]"
        ));
        let set: BTreeSet<String> = ["sells_to_consumers".to_owned()].into();
        assert!(conditions_hold(None, &set));
        assert!(conditions_hold(Some("sells_to_consumers"), &set));
        assert!(conditions_hold(
            Some("sells_to_consumers_and_not_microenterprise"),
            &set
        ));
        assert!(!conditions_hold(Some("hosting"), &set));
        assert!(conditions_hold(Some("hosting_or_sells_to_consumers"), &set));
        assert!(tax_id_matches("^DE[0-9]{9}$", "DE123456789"));
        assert!(!tax_id_matches("^T[0-9]{13}$", "T12"));
    }
}
