//! Report over several sections, human-readable and as JSON.

use std::fmt::Write as _;

use serde_json::json;

use crate::{CheckResult, Outcome};

/// Results of one section.
#[derive(Debug, Clone)]
pub struct Section {
    /// Heading.
    pub title: &'static str,
    /// Results.
    pub results: Vec<CheckResult>,
}

/// Overall report.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Sections in order.
    pub sections: Vec<Section>,
}

impl Report {
    /// `true` if nothing failed.
    pub fn passed(&self) -> bool {
        self.sections
            .iter()
            .flat_map(|s| &s.results)
            .all(|r| !matches!(r.outcome, Outcome::Fail(_)))
    }

    /// Human-readable text.
    pub fn render(&self) -> String {
        let mut s = String::new();
        for sec in &self.sections {
            let _ = writeln!(s, "== {}", sec.title);
            for r in &sec.results {
                let _ = match &r.outcome {
                    Outcome::Pass => writeln!(s, "ok      {}", r.name),
                    Outcome::Skip(w) => writeln!(s, "skip    {} ({w})", r.name),
                    Outcome::Fail(w) => writeln!(s, "FAIL  {}: {w}", r.name),
                };
            }
        }
        let _ = writeln!(
            s,
            "{}",
            if self.passed() {
                "Result: conformant (in the checked points)"
            } else {
                "Result: NOT conformant"
            }
        );
        s
    }

    /// JSON (`{"passed", "sections": [{"title", "checks": [{"name", "outcome", "detail"}]}]}`).
    pub fn to_json(&self) -> serde_json::Value {
        let sections: Vec<_> = self
            .sections
            .iter()
            .map(|sec| {
                let checks: Vec<_> = sec
                    .results
                    .iter()
                    .map(|r| {
                        let (o, d) = match &r.outcome {
                            Outcome::Pass => ("pass", None),
                            Outcome::Skip(w) => ("skip", Some(w.as_str())),
                            Outcome::Fail(w) => ("fail", Some(w.as_str())),
                        };
                        json!({"name": r.name, "outcome": o, "detail": d})
                    })
                    .collect();
                json!({"title": sec.title, "checks": checks})
            })
            .collect();
        json!({"passed": self.passed(), "sections": sections})
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn error_makes_report_non_conforming() {
        let mut r = Report {
            sections: vec![Section {
                title: "t",
                results: vec![
                    CheckResult {
                        name: "a",
                        outcome: Outcome::Pass,
                    },
                    CheckResult {
                        name: "b",
                        outcome: Outcome::Skip("x".into()),
                    },
                ],
            }],
        };
        assert!(r.passed());
        r.sections[0].results.push(CheckResult {
            name: "c",
            outcome: Outcome::Fail("broken".into()),
        });
        assert!(!r.passed());
        assert!(r.render().contains("FAIL  c: broken"));
        let j = r.to_json();
        assert_eq!(j["passed"], false);
        assert_eq!(j["sections"][0]["checks"][2]["outcome"], "fail");
    }
}
