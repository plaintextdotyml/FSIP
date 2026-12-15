//! Records the storages persist (serde for SQLite columns).

use fsip_protocol::orders::{Consent, OrderLineRequest, PaymentOption};
use fsip_protocol::{ConfirmLabel, Order, OrderStatus, OrderSummary, Sha256Hash, UtcTime};
use serde::{Deserialize, Serialize};

/// An order with all server-side details.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderRecord {
    /// ID.
    pub order_id: String,
    /// Account.
    pub sub: String,
    /// Status.
    pub status: OrderStatus,
    /// Line items of the request.
    pub lines: Vec<OrderLineRequest>,
    /// Summary.
    pub summary: OrderSummary,
    /// SHA-256 over JCS(summary).
    pub summary_digest: Sha256Hash,
    /// Required consents.
    pub consents: Vec<Consent>,
    /// Payment methods.
    pub payment_options: Vec<PaymentOption>,
    /// Button-Text.
    pub confirm_label: ConfirmLabel,
    /// Created.
    pub created_at: UtcTime,
    /// Changed.
    pub updated_at: UtcTime,
    /// Expiry while not confirmed.
    pub expires_at: UtcTime,
    /// Withdrawal possible until.
    pub withdrawable_until: Option<UtcTime>,
    /// Reference at the payment provider.
    pub payment_ref: Option<String>,
    /// Withdrawal received.
    pub withdrawn_at: Option<UtcTime>,
    /// Subscription cancelled (only for subscription offers).
    #[serde(default)]
    pub subscription_canceled_at: Option<UtcTime>,
    /// Already processed events of the payment provider.
    #[serde(default)]
    pub payment_events: Vec<String>,
    /// Country of the buyer (tax, market rules).
    #[serde(default)]
    pub country: Option<String>,
    /// Subdivision (ISO 3166-2).
    #[serde(default)]
    pub region: Option<String>,
    /// Consents given on confirmation.
    #[serde(default)]
    pub accepted_consents: Vec<String>,
    /// Subscription cancellation effective at.
    #[serde(default)]
    pub subscription_effective_at: Option<UtcTime>,
}

impl OrderRecord {
    /// Public view (`GET {me}/orders/{id}`).
    pub fn to_order(&self) -> Order {
        Order {
            order_id: self.order_id.clone(),
            status: self.status.clone(),
            summary: Some(self.summary.clone()),
            summary_digest: Some(self.summary_digest),
            created_at: Some(self.created_at),
            updated_at: Some(self.updated_at),
            expires_at: Some(self.expires_at),
            withdrawable_until: self.withdrawable_until,
            withdrawal: Some(self.withdrawal_state()),
        }
    }

    /// State of the right of withdrawal: exists for paid orders to consumers in
    /// countries with a right of withdrawal (EU, GB, unknown) until `withdrawable_until`; expires
    /// with consent to an immediate start (digital content) once fulfilled.
    pub fn withdrawal_state(&self) -> fsip_protocol::orders::WithdrawalState {
        let paid = self
            .summary
            .totals
            .gross
            .bytes()
            .any(|b| (b'1'..=b'9').contains(&b));
        let country_has_right = self.country.as_deref().is_none_or(|c| {
            c.eq_ignore_ascii_case("GB")
                || fsip_protocol::markets::EU.contains(&c.to_ascii_uppercase().as_str())
        });
        let waived = self.status == OrderStatus::Fulfilled
            && self.consents.iter().any(|c| {
                c.consent_type.as_deref() == Some("digital_withdrawal_waiver")
                    && self.accepted_consents.contains(&c.id)
            });
        fsip_protocol::orders::WithdrawalState {
            right: paid && country_has_right,
            until: self.withdrawable_until,
            lost: Some(waived),
            lost_reason: waived.then(|| "digital_content_started".to_owned()),
            received_at: self.withdrawn_at,
        }
    }
}

/// Stored response for idempotency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredResponse {
    /// HTTP-Status.
    pub status: u16,
    /// Content-Type.
    pub content_type: String,
    /// Body.
    pub body: Vec<u8>,
}
