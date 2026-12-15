//! Market rules at the server (change 2027-01-I): block list (`legal.markets_exclude`),
//! high-risk countries (blocked without `markets.unlocked`) and market rules per country
//! (`markets.rules`). The client only hides; enforcement happens here, when an order
//! is created. The rules come from the published server manifest and
//! are reread on every publication via `{admin}` and at startup.

use std::sync::RwLock;

use fsip_protocol::ServerManifest;
use fsip_protocol::markets::{self, ItemFacts, MarketVerdict, MarketsBlock};

/// Rules from the server manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarketPolicy {
    /// `markets` in the manifest.
    pub block: Option<MarketsBlock>,
    /// `legal.markets_exclude`.
    pub exclude: Vec<String>,
}

impl MarketPolicy {
    /// From a server manifest.
    pub fn of_manifest(m: &ServerManifest) -> Self {
        Self {
            block: m.markets.clone(),
            exclude: m
                .legal
                .as_ref()
                .and_then(|l| l.markets_exclude.clone())
                .unwrap_or_default(),
        }
    }

    /// Verdict for an item in a country (high-risk countries first).
    pub fn verdict(&self, country: &str, facts: &ItemFacts<'_>) -> MarketVerdict {
        if markets::blocked_by_default(self.block.as_ref(), country) {
            return MarketVerdict::NotAvailable;
        }
        markets::evaluate(
            self.block.as_ref(),
            Some(&self.exclude),
            Some(country),
            facts,
        )
    }
}

/// Current rules, shared by all handlers.
#[derive(Debug, Default)]
pub struct MarketGate {
    policy: RwLock<MarketPolicy>,
}

impl MarketGate {
    /// Sets the rules (after a publication, at startup, in tests).
    pub fn set(&self, p: MarketPolicy) {
        if let Ok(mut g) = self.policy.write() {
            *g = p;
        }
    }

    /// Copy of the current rules.
    pub fn get(&self) -> MarketPolicy {
        self.policy.read().map(|g| g.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russia_locked_without_unlock() {
        let p = MarketPolicy::default();
        let f = ItemFacts {
            id: "x",
            kind: Some("app"),
            edition: None,
            free: true,
        };
        assert_eq!(p.verdict("RU", &f), MarketVerdict::NotAvailable);
        assert_eq!(p.verdict("DE", &f), MarketVerdict::Available);
        let open = MarketPolicy {
            block: Some(MarketsBlock {
                rules: None,
                unlocked: Some(vec!["RU".into()]),
            }),
            exclude: vec![],
        };
        assert_eq!(open.verdict("RU", &f), MarketVerdict::Available);
    }
}
