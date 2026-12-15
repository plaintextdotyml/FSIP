//! Store → Moderation (change 2027-01-J3): queue, decisions with
//! required fields (action, ground, legal basis or clause, facts),
//! statement templates, store replies, appeals and numbers for a
//! transparency report. Everything goes through `admin@1` and is in the server's audit log.
//!
//! User text arrives here only as data; the UI shows it as
//! plain text (sanitized, never as a link).

use fsip_admin::proto::{AppealResolution, FeedbackReply};
use fsip_protocol::feedback::{DECISION_ACTIONS, DecisionRequest};
use fsip_protocol::user_text::sanitize_user_text;
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, invalid};

/// Statement template (project `moderation-templates.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasonTemplate {
    /// ID.
    pub id: String,
    /// Short name in the list.
    pub name: String,
    /// Action (`removed`, `visibility_restricted`, …).
    pub action: String,
    /// `illegal` or `terms`.
    pub ground: String,
    /// Legal basis or clause of the rules.
    pub reference: String,
    /// Facts (template, adjusted before sending).
    pub facts: String,
}

fn tpl(
    id: &str,
    name: &str,
    action: &str,
    ground: &str,
    reference: &str,
    facts: &str,
) -> ReasonTemplate {
    ReasonTemplate {
        id: id.into(),
        name: name.into(),
        action: action.into(),
        ground: ground.into(),
        reference: reference.into(),
        facts: facts.into(),
    }
}

/// Templates if the project has none of its own.
pub fn default_templates() -> Vec<ReasonTemplate> {
    vec![
        tpl(
            "spam",
            "Spam or advertising",
            "removed",
            "terms",
            "Community rules: no advertising or spam",
            "The text advertises an unrelated product or repeats the same message.",
        ),
        tpl(
            "abuse",
            "Insults or harassment",
            "removed",
            "terms",
            "Community rules: be respectful",
            "The text insults or harasses another person.",
        ),
        tpl(
            "personal",
            "Personal data",
            "removed",
            "terms",
            "Community rules: no personal data of others",
            "The text contains personal data of another person.",
        ),
        tpl(
            "off_topic",
            "Not about the product",
            "visibility_restricted",
            "terms",
            "Community rules: stay on topic",
            "The review is not about the product.",
        ),
        tpl(
            "illegal",
            "Illegal content",
            "removed",
            "illegal",
            "",
            "The text appears to be illegal content. Law and article: ",
        ),
    ]
}

fn templates_path(p: &fsip_cli::project::Project) -> std::path::PathBuf {
    p.path("moderation-templates.json")
}

fn clean(v: &str, max: usize) -> String {
    sanitize_user_text(v, true, max)
}

/// Checks a template (same rules as a decision; `reference` may be empty for
/// templates but must then be filled in when deciding).
fn check_template(t: &ReasonTemplate) -> Result<()> {
    if t.id.is_empty()
        || t.id.len() > 40
        || !t
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(invalid("template id").with("field", "id"));
    }
    if t.name.trim().is_empty() || t.name.chars().count() > 80 {
        return Err(invalid("template name").with("field", "name"));
    }
    if !DECISION_ACTIONS.contains(&t.action.as_str()) {
        return Err(invalid("template action").with("field", "action"));
    }
    if !matches!(t.ground.as_str(), "illegal" | "terms") {
        return Err(invalid("template ground").with("field", "ground"));
    }
    Ok(())
}

/// Input of a decision from Studio.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DecisionForm {
    /// Action or `keep` (stays visible, report resolved).
    pub action: String,
    /// `illegal` or `terms`.
    #[serde(default)]
    pub ground: String,
    /// Legal basis or clause.
    #[serde(default)]
    pub reference: String,
    /// Facts.
    #[serde(default)]
    pub facts: String,
    /// `notice` (after a report) or `own_initiative`.
    #[serde(default)]
    pub source: String,
}

/// Builds the body; empty required fields are an error with the field name.
pub fn decision_of(f: &DecisionForm) -> Result<DecisionRequest> {
    if !DECISION_ACTIONS.contains(&f.action.as_str()) {
        return Err(invalid("action").with("field", "action"));
    }
    if !matches!(f.ground.as_str(), "illegal" | "terms") {
        return Err(invalid("ground").with("field", "ground"));
    }
    let reference = clean(&f.reference, 500);
    if reference.trim().is_empty() {
        return Err(invalid("reference is required").with("field", "reference"));
    }
    let facts = clean(&f.facts, fsip_protocol::feedback::MAX_COMMENT_CHARS);
    if facts.trim().is_empty() {
        return Err(invalid("facts are required").with("field", "facts"));
    }
    Ok(DecisionRequest {
        action: f.action.clone(),
        ground: f.ground.clone(),
        reference,
        facts,
        source: Some(
            if f.source == "own_initiative" {
                "own_initiative"
            } else {
                "notice"
            }
            .into(),
        ),
        until: None,
        automated_detection: false,
    })
}

/// Sanitize user text in server responses (second line of defense after the server):
/// control characters, direction overrides, invisible format characters, length.
pub fn clean_texts(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                match (k.as_str(), &mut *x) {
                    ("text" | "appeal_text" | "facts" | "reason", serde_json::Value::String(s)) => {
                        *s = sanitize_user_text(s, true, 4_000);
                    }
                    ("title" | "name" | "reference", serde_json::Value::String(s)) => {
                        *s = fsip_protocol::user_text::sanitize_line(s, 200);
                    }
                    _ => clean_texts(x),
                }
            }
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(clean_texts),
        _ => {}
    }
}

/// Numbers as CSV (one metric per line) for the transparency report.
pub fn stats_csv(v: &serde_json::Value) -> String {
    let mut out = String::from("metric,key,value\n");
    if let Some(o) = v.as_object() {
        for (k, x) in o {
            match x {
                serde_json::Value::Object(m) => {
                    for (kk, n) in m {
                        out.push_str(&format!("{k},{kk},{n}\n"));
                    }
                }
                serde_json::Value::Number(n) => out.push_str(&format!("{k},,{n}\n")),
                _ => {}
            }
        }
    }
    out
}

impl Studio {
    /// Queue (`reported`, `pending`, `published`, `removed`, `restricted`).
    pub async fn moderation_queue(&self, state: Option<String>) -> Result<serde_json::Value> {
        Ok(self
            .client()
            .await?
            .feedback_queue(state.as_deref())
            .await?)
    }

    /// Decision (action) or "Keep".
    pub async fn moderation_decide(
        &self,
        id: &str,
        form: DecisionForm,
    ) -> Result<serde_json::Value> {
        let c = self.client().await?;
        if form.action == "keep" {
            return Ok(c.feedback_keep(id).await?);
        }
        let req = decision_of(&form)?;
        Ok(serde_json::to_value(c.feedback_decision(id, &req).await?).unwrap_or_default())
    }

    /// Store reply under a post.
    pub async fn moderation_reply(&self, id: &str, text: &str) -> Result<serde_json::Value> {
        let text = clean(text, fsip_protocol::feedback::MAX_COMMENT_CHARS);
        if text.trim().is_empty() {
            return Err(invalid("reply text").with("field", "text"));
        }
        let req = FeedbackReply { text, name: None };
        Ok(self.client().await?.feedback_reply(id, &req).await?)
    }

    /// Open appeals.
    pub async fn moderation_appeals(&self) -> Result<serde_json::Value> {
        let mut v = self.client().await?.feedback_appeals().await?;
        clean_texts(&mut v);
        Ok(v)
    }

    /// Decide an appeal (`upheld` or `reversed`) with a statement.
    pub async fn moderation_resolve(
        &self,
        id: &str,
        outcome: &str,
        reason: &str,
    ) -> Result<serde_json::Value> {
        if !matches!(outcome, "upheld" | "reversed") {
            return Err(invalid("outcome").with("field", "outcome"));
        }
        let reason = clean(reason, fsip_protocol::feedback::MAX_COMMENT_CHARS);
        if reason.trim().is_empty() {
            return Err(invalid("reason is required").with("field", "reason"));
        }
        let req = AppealResolution {
            outcome: outcome.into(),
            reason,
        };
        Ok(
            serde_json::to_value(self.client().await?.feedback_resolve(id, &req).await?)
                .unwrap_or_default(),
        )
    }

    /// Numbers for the transparency report, with CSV.
    pub async fn moderation_stats(&self) -> Result<serde_json::Value> {
        let v = self.client().await?.feedback_stats().await?;
        let csv = stats_csv(&v);
        Ok(serde_json::json!({"stats": v, "csv": csv}))
    }

    /// The project's statement templates (otherwise the bundled ones).
    pub async fn moderation_templates(&self) -> Result<Vec<ReasonTemplate>> {
        self.with(|o| {
            let own: Option<Vec<ReasonTemplate>> =
                fsip_cli::fsutil::read_json_opt(&templates_path(&o.p))?;
            Ok(own.unwrap_or_else(default_templates))
        })
        .await
    }

    /// Save statement templates.
    pub async fn moderation_templates_set(
        &self,
        list: Vec<ReasonTemplate>,
    ) -> Result<Vec<ReasonTemplate>> {
        if list.len() > 100 {
            return Err(invalid("too many templates"));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for mut t in list {
            t.name = clean(&t.name, 80);
            t.reference = clean(&t.reference, 500);
            t.facts = clean(&t.facts, fsip_protocol::feedback::MAX_COMMENT_CHARS);
            check_template(&t)?;
            if !seen.insert(t.id.clone()) {
                return Err(invalid("duplicate template id").with("field", "id"));
            }
            out.push(t);
        }
        self.with(|o| {
            fsip_cli::fsutil::write_json_pretty(&templates_path(&o.p), &out)?;
            Ok(out)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_valid() {
        for t in default_templates() {
            check_template(&t).unwrap();
        }
    }

    #[test]
    fn decision_needs_required_fields() {
        let mut f = DecisionForm {
            action: "removed".into(),
            ground: "terms".into(),
            reference: "Rule 2".into(),
            facts: "Spam link".into(),
            source: String::new(),
        };
        let r = decision_of(&f).unwrap();
        assert_eq!(r.source.as_deref(), Some("notice"));
        f.reference = " \u{202e} ".into();
        assert_eq!(decision_of(&f).unwrap_err().params["field"], "reference");
        f.reference = "Rule 2".into();
        f.facts.clear();
        assert_eq!(decision_of(&f).unwrap_err().params["field"], "facts");
        f.facts = "x".into();
        f.action = "nuke".into();
        assert!(decision_of(&f).is_err());
    }

    #[test]
    fn texts_are_sanitized() {
        let mut v = serde_json::json!({"entries": [{"text": "a\u{202e}b\u{0007}", "author": {"name": "X\u{2066}Y"}, "rating": 4}]});
        clean_texts(&mut v);
        assert_eq!(v["entries"][0]["text"], "ab");
        assert_eq!(v["entries"][0]["author"]["name"], "XY");
        assert_eq!(v["entries"][0]["rating"], 4);
    }

    #[test]
    fn csv_rows() {
        let csv =
            stats_csv(&serde_json::json!({"entries": 3, "decisions_by_action": {"removed": 2}}));
        assert!(csv.contains("entries,,3\n") && csv.contains("decisions_by_action,removed,2\n"));
    }
}
