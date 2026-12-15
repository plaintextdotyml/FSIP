//! `fsip profile`, `fsip legal check`, `fsip markets` (change 2027-01-I).
//!
//! Country profiles are a tool, not legal advice. `fsip legal check` reports
//! which details a declared profile requires and what is missing; an error code only means
//! "a `must` rule with a checkable field is not satisfied".

use std::collections::BTreeSet;
use std::path::Path;

use fsip_protocol::markets::{HIGH_RISK, MarketsBlock, is_country, is_high_risk};
use fsip_protocol::{Item, Legal};
use serde::Serialize;

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::project::Project;

fn bundled() -> Result<&'static fsip_profiles::ProfileSet> {
    fsip_profiles::bundled().map_err(|e| CliError::Usage(e.to_string()))
}

/// `fsip profile list`.
pub fn profile_list() -> Result<String> {
    let set = bundled()?;
    let mut out = format!(
        "Bundle {} ({}), publisher key {}\n",
        set.index().bundle,
        set.index().issued,
        &set.key_id()[..16.min(set.key_id().len())]
    );
    for e in &set.index().profiles {
        let p = set.resolve(&e.code);
        out.push_str(&format!(
            "{:<4} {:<18} {:<8} as of {}  review by {}  {}\n",
            e.code,
            e.version,
            p.as_ref().map_or("", |p| p.risk_level()),
            p.as_ref().map_or("", |p| p.as_of()),
            p.as_ref().map_or("", |p| p.review_by()),
            &e.sha256.to_string()[..19],
        ));
    }
    out.push_str("Not legal advice.\n");
    Ok(out)
}

/// `fsip profile show <code>`: resolved profile (with inheritance) as JSON.
pub fn profile_show(code: &str) -> Result<String> {
    let p = bundled()?
        .resolve(code)
        .ok_or_else(|| CliError::Usage(format!("no profile for {code}")))?;
    serde_json::to_string_pretty(p.raw()).map_err(crate::error::json_err("profile"))
}

/// `fsip profile verify [--dir D] [--key HEX]`: signature, hashes, schema.
pub fn profile_verify(dir: Option<&Path>, keys: &[String]) -> Result<String> {
    let set = match dir {
        None => bundled()?.clone(),
        Some(d) => {
            let index = std::fs::read(d.join("index.dsse.json")).map_err(|e| CliError::Io {
                path: d.join("index.dsse.json"),
                source: e,
            })?;
            let ks: Vec<&str> = if keys.is_empty() {
                fsip_profiles::PUBLISHER_KEYS.to_vec()
            } else {
                keys.iter().map(String::as_str).collect()
            };
            fsip_profiles::ProfileSet::load(&index, &|n| std::fs::read(d.join(n)).ok(), &ks)
                .map_err(|e| CliError::Usage(e.to_string()))?
        }
    };
    let mut out = format!(
        "{} profiles checked (signature, SHA-256, schema), bundle {}\n",
        set.codes().len(),
        set.index().bundle
    );
    // Hints for operators: patterns, sources, official hosts (appendix B4, change 2027-01-J).
    let mut errors = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for code in set.codes() {
        let Some(p) = set.resolve(&code) else {
            continue;
        };
        let (err, warn) = p.hint_findings(&set.index().official_hosts);
        errors.extend(err.into_iter().map(|e| format!("{code}: {e}")));
        for w in warn {
            if seen.insert(w.clone()) {
                out.push_str(&format!("Warning: {w}\n"));
            }
        }
    }
    if !errors.is_empty() {
        return Err(CliError::Usage(errors.join("\n")));
    }
    Ok(out)
}

/// `fsip profile sign --dir D --key-file F`: re-sign the index (client publisher).
pub fn profile_sign(dir: &Path, key_file: &Path, bundle: &str, publisher: &str) -> Result<String> {
    let hexkey = std::fs::read_to_string(key_file).map_err(|e| CliError::Io {
        path: key_file.to_path_buf(),
        source: e,
    })?;
    let raw: [u8; 32] = hex::decode(hexkey.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| CliError::Key("key file: expected 32 bytes as hex".into()))?;
    let key = fsip_trust::KeyPair::from_secret_bytes(&raw);
    let issued: String = fsip_protocol::UtcTime::now_system()
        .to_string()
        .chars()
        .take(10)
        .collect();
    let env = fsip_profiles::sign_dir(dir, &key, bundle, &issued, publisher)
        .map_err(|e| CliError::Usage(e.to_string()))?;
    fsutil::write_atomic(&dir.join("index.dsse.json"), &env)?;
    Ok(format!(
        "index.dsse.json signed with {}\n",
        hex::encode(key.public_key().to_bytes())
    ))
}

/// A finding of `fsip legal check`.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// Country.
    pub country: String,
    /// Rule or check.
    pub rule: String,
    /// `must`, `should`, `may`.
    pub level: String,
    /// `missing`, `ok`, `info`.
    pub status: String,
    /// Legal basis.
    pub basis: String,
    /// Security level.
    pub confidence: String,
    /// Missing fields.
    pub fields: Vec<String>,
    /// Hint for operators (appendix B4; without an official source in the form "check whether").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Sources of the hint (official ones first).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<fsip_profiles::SourceInfo>,
}

/// Result of `fsip legal check`.
#[derive(Debug, Clone, Serialize)]
pub struct LegalReport {
    /// Findings.
    pub findings: Vec<Finding>,
    /// Violated `must` rules with a checkable field (≠ unclear).
    pub errors: usize,
    /// Note.
    pub not_legal_advice: bool,
}

/// `fsip legal check --country DE,FR [--when sells_to_consumers,…]`.
pub fn legal_check(p: &Project, countries: &[String], when: &[String]) -> Result<LegalReport> {
    let set = bundled()?;
    let legal: Legal = fsutil::read_json_opt(&p.legal_path())?.unwrap_or_default();
    let doc = serde_json::json!({"legal": serde_json::to_value(&legal).map_err(crate::error::json_err("legal"))?});
    let items: Vec<Item> = p
        .item_ids()?
        .iter()
        .filter_map(|id| fsutil::read_json(&p.item_path(id)).ok())
        .collect();
    let mut conds: BTreeSet<String> = when.iter().map(|w| w.trim().to_owned()).collect();
    if items
        .iter()
        .any(|i| i.entry.access == fsip_protocol::ItemAccess::Purchase)
    {
        conds.insert("consumer_offer".into());
    }
    let countries: Vec<String> = if countries.is_empty() {
        legal
            .profiles
            .iter()
            .flatten()
            .map(|d| d.code.clone())
            .collect()
    } else {
        countries
            .iter()
            .map(|c| c.trim().to_ascii_uppercase())
            .collect()
    };
    let mut findings = Vec::new();
    for c in &countries {
        let prof = set
            .resolve(c)
            .ok_or_else(|| CliError::Usage(format!("no profile for {c}")))?;
        for r in prof.rules() {
            if !fsip_profiles::conditions_hold(r.when.as_deref(), &conds) {
                continue;
            }
            let missing: Vec<String> = r
                .fields
                .iter()
                .filter(|f| f.starts_with("legal.") && !fsip_profiles::field_present(&doc, f))
                .cloned()
                .collect();
            let checkable = r.fields.iter().any(|f| f.starts_with("legal."));
            let sources: Vec<fsip_profiles::SourceInfo> = r
                .hint
                .iter()
                .flat_map(|h| h.learn_more.iter())
                .filter_map(|id| prof.source_info(id))
                .collect();
            let hint = r
                .hint
                .as_ref()
                .map(|h| h.shown(sources.first().is_some_and(|s| s.official)));
            findings.push(Finding {
                hint,
                sources,
                country: c.clone(),
                rule: r.id.clone(),
                status: if !checkable {
                    "info"
                } else if missing.is_empty() {
                    "ok"
                } else {
                    "missing"
                }
                .into(),
                level: r.level.clone(),
                basis: r.basis.clone(),
                confidence: r.confidence.clone(),
                fields: missing,
            });
        }
        // Price type per destination country.
        let net_ok = prof.net_prices();
        for i in &items {
            if let Some(fsip_protocol::catalog::PriceHint::Price(pr)) = &i.entry.price_hint {
                if !net_ok && pr.price_type != fsip_protocol::PriceType::Gross {
                    findings.push(Finding {
                        country: c.clone(),
                        rule: format!("price_type:{}", i.entry.id),
                        level: "must".into(),
                        status: "missing".into(),
                        basis: "tax.consumer_price".into(),
                        confidence: "sure".into(),
                        fields: vec!["item.price_hint.price_type".into()],
                        hint: None,
                        sources: Vec::new(),
                    });
                }
            }
            if i.target_audience
                .as_ref()
                .and_then(|t| t.max_age)
                .is_some_and(|a| a < 13)
            {
                findings.push(Finding {
                    country: c.clone(),
                    rule: format!("children:{}", i.entry.id),
                    level: "should".into(),
                    status: "info".into(),
                    basis: "target_audience under 13 (e.g. COPPA, GDPR Art. 8)".into(),
                    confidence: "likely".into(),
                    fields: vec![],
                    hint: None,
                    sources: Vec::new(),
                });
            }
        }
        // Pattern of the tax ID.
        if let Some(spec) = prof.seller_tax_id(&[]) {
            for t in legal.tax_ids().iter().filter(|t| t.scheme == spec.scheme) {
                if let Some(pat) = &spec.pattern {
                    if !fsip_profiles::tax_id_matches(pat, &t.value) {
                        findings.push(Finding {
                            country: c.clone(),
                            rule: format!("tax_id:{}", t.scheme),
                            level: "should".into(),
                            status: "missing".into(),
                            basis: format!("pattern {pat}"),
                            confidence: "likely".into(),
                            fields: vec![format!("legal.operator.tax_ids[scheme={}]", t.scheme)],
                            hint: None,
                            sources: Vec::new(),
                        });
                    }
                }
            }
        }
    }
    let errors = findings
        .iter()
        .filter(|f| f.level == "must" && f.status == "missing" && f.confidence != "unclear")
        .count();
    Ok(LegalReport {
        findings,
        errors,
        not_legal_advice: true,
    })
}

/// Text for `fsip legal check`.
pub fn describe(r: &LegalReport) -> String {
    let mut out = String::new();
    for f in &r.findings {
        out.push_str(&format!(
            "{:<3} {:<7} {:<8} {:<28} {}{}\n",
            f.country,
            f.level,
            f.status,
            f.rule,
            f.basis,
            if f.fields.is_empty() {
                String::new()
            } else {
                format!(" – missing: {}", f.fields.join(", "))
            }
        ));
        // For violated rules: the hint and the first official source.
        if f.status == "missing" {
            if let Some(h) = &f.hint {
                out.push_str(&format!("    {h}\n"));
            }
            if let Some(s) = f.sources.iter().find(|s| s.official) {
                out.push_str(&format!("    {} – {}: {}\n", s.publisher, s.title, s.url));
            }
        }
    }
    out.push_str(&format!(
        "{} violated must rules. A tool, not legal advice.\n",
        r.errors
    ));
    out
}

/// `fsip markets enable <CODE> [--acknowledge --name N]`: unlock a country. High-risk
/// countries only with `--acknowledge` and a name (the confirmation does not go into the
/// audit log automatically on the next `fsip push`; use Studio for that).
pub fn markets_enable(
    p: &Project,
    code: &str,
    acknowledge: bool,
    name: Option<&str>,
) -> Result<String> {
    let code = code.trim().to_ascii_uppercase();
    if !is_country(&code) {
        return Err(CliError::Usage(format!(
            "{code}: expected two uppercase letters"
        )));
    }
    let mut legal: Legal = fsutil::read_json_opt(&p.legal_path())?.unwrap_or_default();
    let mut block: MarketsBlock = fsutil::read_json_opt(&p.markets_path())?.unwrap_or_default();
    if is_high_risk(&code) {
        let n = name.map(str::trim).filter(|n| !n.is_empty());
        if !acknowledge || n.is_none() {
            return Err(CliError::Usage(format!(
                "{code} is a high-risk country: sanctions and export bans take precedence over any profile. Unlock only with --acknowledge and --name (checking whether delivery is allowed is up to the operator)."
            )));
        }
        let u = block.unlocked.get_or_insert_with(Vec::new);
        if !u.contains(&code) {
            u.push(code.clone());
        }
    }
    if let Some(ex) = legal.markets_exclude.as_mut() {
        ex.retain(|c| c != &code);
    }
    fsutil::write_json_pretty(&p.legal_path(), &legal)?;
    fsutil::write_json_pretty(&p.markets_path(), &block)?;
    Ok(format!("{code} unlocked; now run `fsip publish`.\n"))
}

/// `fsip markets exclude <CODE>`: block a country (block list `legal.markets_exclude`).
pub fn markets_exclude(p: &Project, code: &str) -> Result<String> {
    let code = code.trim().to_ascii_uppercase();
    if !is_country(&code) {
        return Err(CliError::Usage(format!(
            "{code}: expected two uppercase letters"
        )));
    }
    let mut legal: Legal = fsutil::read_json_opt(&p.legal_path())?.unwrap_or_default();
    let ex = legal
        .markets_exclude
        .get_or_insert_with(|| HIGH_RISK.iter().map(|c| (*c).to_owned()).collect());
    if !ex.contains(&code) {
        ex.push(code.clone());
    }
    fsutil::write_json_pretty(&p.legal_path(), &legal)?;
    if let Some(mut b) = fsutil::read_json_opt::<MarketsBlock>(&p.markets_path())? {
        if let Some(u) = b.unlocked.as_mut() {
            u.retain(|c| c != &code);
        }
        fsutil::write_json_pretty(&p.markets_path(), &b)?;
    }
    Ok(format!("{code} blocked; now run `fsip publish`.\n"))
}
