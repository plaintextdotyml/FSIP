//! Personal, typed notices (`notices@1`, spec §9 "Notices to accounts", change
//! 2027-01-J3). A notice carries **no** text: the client words what the user
//! reads.

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::time::UtcTime;

/// Known types (spec §9.2). The client skips unknown ones.
pub const TYPES: [&str; 11] = [
    "feedback.reply",
    "feedback.publisher_reply",
    "feedback.decision",
    "report.decision",
    "order.changed",
    "order.withdrawal_received",
    "subscription.renewal_upcoming",
    "subscription.canceled",
    "entitlement.granted",
    "entitlement.ending",
    "entitlement.ended",
];

/// Allowed targets (`ref.to`).
pub const REF_TARGETS: [&str; 6] = ["item", "post", "entry", "order", "subscription", "decision"];

/// Maximum number per account at the server.
pub const MAX_PER_ACCOUNT: usize = 500;

/// Reference of a notice.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoticeRef {
    /// Target.
    pub to: String,
    /// ID of the target (post, decision, order, subscription).
    pub id: Option<String>,
    /// Item.
    pub item: Option<String>,
    /// Feed.
    pub feed: Option<String>,
    /// Post.
    pub post: Option<String>,
}

/// A notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    /// ID.
    pub id: String,
    /// Type.
    #[serde(rename = "type")]
    pub kind: String,
    /// Time.
    pub created_at: UtcTime,
    /// Reference.
    #[serde(rename = "ref")]
    pub target: NoticeRef,
}

impl Notice {
    /// Known type and allowed target?
    pub fn is_known(&self) -> bool {
        TYPES.contains(&self.kind.as_str()) && REF_TARGETS.contains(&self.target.to.as_str())
    }
}

/// Response of `GET {me}/notices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeList {
    /// Notices, oldest first.
    pub notices: Vec<Notice>,
    /// Continuation.
    pub cursor: Option<String>,
    /// More available.
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_allowed() {
        let ok = r#"{"id":"n_1","type":"feedback.reply","created_at":"2026-12-14T08:00:00Z","ref":{"to":"entry","id":"e_1"}}"#;
        assert!(serde_json::from_str::<Notice>(ok).unwrap().is_known());
        let with_text = r#"{"id":"n_1","type":"feedback.reply","created_at":"2026-12-14T08:00:00Z","ref":{"to":"entry"},"text":"Click here"}"#;
        assert!(serde_json::from_str::<Notice>(with_text).is_err());
        let unknown = r#"{"id":"n_1","type":"x.promo","created_at":"2026-12-14T08:00:00Z","ref":{"to":"item"}}"#;
        assert!(!serde_json::from_str::<Notice>(unknown).unwrap().is_known());
    }
}
