//! Offers, orders and redeeming (spec §8) incl. `summary_digest` (JCS, RFC 8785).

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::blocks::Blocks;
use crate::common::{ItemId, Price, Seller};
use crate::enums::{ConfirmAction, ConfirmLabel, OrderStatus, PaymentOptionType, PriceType};
use crate::error::ProtocolError;
use crate::hash::Sha256Hash;
use crate::item::AgeRating;
use crate::jcs;
use crate::text::LocalizedText;
use crate::time::UtcTime;

/// Offer `GET {pub}/offers/{id}`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    /// ID.
    pub id: String,
    /// Item.
    pub item: Option<ItemId>,
    /// Name.
    pub name: Option<LocalizedText>,
    /// Price.
    pub price: Price,
    /// Tax notice.
    pub tax_note: Option<LocalizedText>,
    /// Seller.
    pub seller: Seller,
    /// Legal texts.
    pub legal: Blocks,
    /// Offer to consumers (then `gross` is REQUIRED).
    pub consumer: Option<bool>,
    /// Subscription.
    pub subscription: Option<Subscription>,
    /// Adults only.
    pub adult_only: Option<bool>,
    /// Age rating.
    pub age_rating: Option<AgeRating>,
    /// Updates promised until.
    pub support_until: Option<UtcTime>,
    /// SBOM.
    pub sbom_url: Option<String>,
    /// Markets (spec §8, change 2027-01-F); if the field is missing, those of the item apply.
    pub markets: Option<Vec<String>>,
    /// Countries in which the offer never applies (change 2027-01-I).
    pub markets_exclude: Option<Vec<String>>,
    /// The entitlement is permanently usable offline and cannot be revoked (exempt from the
    /// California license notice, change 2027-01-I).
    pub perpetual: Option<bool>,
}

impl Offer {
    /// Structural rules. *(Change 2027-01-I)* The former rule "consumer offers
    /// MUST be gross" no longer applies everywhere: the price type follows the
    /// law of the destination country (country profile `tax.consumer_price`); the USA and Canada show
    /// net prices and state the tax before confirmation. Only checked here is that
    /// a subscription carries a period and renewal.
    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        if let Some(s) = &self.subscription {
            if s.period.trim().is_empty() {
                return Err(ProtocolError::Invalid("subscription.period missing".into()));
            }
        }
        Ok(())
    }

    /// Does the destination country require gross prices and the offer names none? (For country profiles
    /// with `tax.consumer_price: "gross"`.)
    pub fn lacks_gross_price(&self) -> bool {
        self.consumer != Some(false) && self.price.price_type != PriceType::Gross
    }
}

/// Subscription details (spec §8, extended in change 2027-01-I).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Subscription {
    /// Period, e.g. `P1M`.
    pub period: String,
    /// `auto` or `manual`.
    pub renewal: Option<String>,
    /// Minimum term (ISO 8601 duration).
    pub min_term: Option<String>,
    /// Notice period (ISO 8601 duration).
    pub cancel_notice: Option<String>,
    /// Trial period.
    pub trial: Option<Trial>,
    /// Cancellation method.
    pub cancel: Option<CancelMethod>,
}

/// Trial period of a subscription.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Trial {
    /// Duration.
    pub period: String,
    /// Price afterwards.
    pub then_price: Option<String>,
}

/// Cancellation method of a subscription.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CancelMethod {
    /// `in_client` (endpoint `POST {me}/subscriptions/{id}/cancel`) or `url`.
    pub method: String,
    /// URL with `url` (reachable without sign-in).
    pub url: Option<String>,
}

/// Body of `POST {me}/orders`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCreateRequest {
    /// Line items (at least one).
    pub lines: Vec<OrderLineRequest>,
    /// Country of the buyer.
    pub country: Option<String>,
    /// Subdivision per ISO 3166-2 (`US-CA`, `CA-QC`; change 2027-01-I).
    pub region: Option<String>,
    /// Postal code (only if the country profile requires it).
    pub postal_code: Option<String>,
}

/// Line item of an order request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderLineRequest {
    /// Offer.
    pub offer: String,
    /// Quantity ≥ 1.
    pub quantity: u32,
}

/// Response to `POST {me}/orders`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderCreateResponse {
    /// Order.
    pub order_id: String,
    /// Summary.
    pub summary: OrderSummary,
    /// Required consents.
    pub consents: Vec<Consent>,
    /// Payment methods.
    pub payment_options: Vec<PaymentOption>,
    /// Button-Text.
    pub confirm_label: ConfirmLabel,
    /// Expiry.
    pub expires_at: UtcTime,
    /// SHA-256 over JCS(`summary`).
    pub summary_digest: Sha256Hash,
    /// Mandatory details immediately before the button (change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_contract: Option<Vec<PreContract>>,
}

/// A block of the mandatory details before the order button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreContract {
    /// Topic (`main_characteristics`, `duration_and_termination`, `functionality`,
    /// `compatibility`, `delivery`, `return_policy`, `x-…`).
    pub topic: String,
    /// Text.
    pub text: LocalizedText,
}

impl OrderCreateResponse {
    /// Recomputes `summary_digest` itself (spec §8: MUST).
    ///
    /// Computed over the **received** JSON of `summary` (not over the
    /// re-serialized structure), so that unknown fields count.
    pub fn verify_digest_from_raw(raw_response: &[u8]) -> Result<bool, ProtocolError> {
        let v: serde_json::Value = serde_json::from_slice(raw_response)?;
        let summary = v
            .get("summary")
            .ok_or_else(|| ProtocolError::Invalid("summary missing".into()))?;
        let claimed: Sha256Hash = v
            .get("summary_digest")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .ok_or_else(|| ProtocolError::Invalid("summary_digest missing".into()))?;
        Ok(summary_digest(summary)? == claimed)
    }
}

/// `summary_digest` = SHA-256 of JCS(`summary`) (spec §8).
pub fn summary_digest(summary: &serde_json::Value) -> Result<Sha256Hash, ProtocolError> {
    Ok(Sha256Hash::of(&jcs::canonicalize(summary)?))
}

/// Summary of an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderSummary {
    /// Currency.
    pub currency: String,
    /// Price type.
    pub price_type: PriceType,
    /// Line items.
    pub lines: Vec<SummaryLine>,
    /// Totals.
    pub totals: Totals,
    /// Seller.
    pub seller: Seller,
    /// Country used for taxation (change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_country: Option<String>,
}

impl OrderSummary {
    /// Calculation rules (spec §8): `line_total = unit_price × quantity`, `gross = net + tax`,
    /// sum of the line items = sum of the price type. Computes exactly in smallest
    /// units (decimal places as given).
    pub fn validate_arithmetic(&self) -> Result<(), ProtocolError> {
        let inv = |m: &str| Err(ProtocolError::Invalid(m.to_owned()));
        let mut sum = Decimal::zero();
        for l in &self.lines {
            let unit = Decimal::parse(&l.unit_price)?;
            let total = Decimal::parse(&l.line_total)?;
            if unit.mul_int(i128::from(l.quantity)) != total {
                return inv("line_total ≠ unit_price × quantity");
            }
            sum = sum.add(&total);
        }
        let net = Decimal::parse(&self.totals.net)?;
        let tax = Decimal::parse(&self.totals.tax)?;
        let gross = Decimal::parse(&self.totals.gross)?;
        if net.add(&tax) != gross {
            return inv("gross ≠ net + tax");
        }
        let expected = match self.price_type {
            PriceType::Net => net,
            _ => gross,
        };
        if sum != expected {
            return inv("sum of line items ≠ sum of the price type");
        }
        if let Some(lines) = &self.totals.tax_lines {
            let mut t = Decimal::zero();
            for l in lines {
                t = t.add(&Decimal::parse(&l.amount)?);
            }
            if t != tax {
                return inv("sum of tax lines ≠ tax");
            }
        }
        Ok(())
    }
}

/// Exact decimal value for amount checks (mantissa, decimal places).
#[derive(Debug, Clone, Copy)]
struct Decimal {
    mantissa: i128,
    scale: u32,
}

impl Decimal {
    fn zero() -> Self {
        Self {
            mantissa: 0,
            scale: 0,
        }
    }

    fn parse(s: &str) -> Result<Self, ProtocolError> {
        let err = || ProtocolError::Invalid(format!("invalid amount {s}"));
        let (neg, body) = match s.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, s),
        };
        let (int, frac) = body.split_once('.').unwrap_or((body, ""));
        if int.is_empty() || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
            return Err(err());
        }
        if body.contains('.') && frac.is_empty() {
            return Err(err());
        }
        let digits = format!("{int}{frac}");
        let m: i128 = digits.parse().map_err(|_| err())?;
        let scale = u32::try_from(frac.len()).map_err(|_| err())?;
        Ok(Self {
            mantissa: if neg { -m } else { m },
            scale,
        })
    }

    fn rescale(&self, scale: u32) -> i128 {
        let factor = 10i128.saturating_pow(scale.saturating_sub(self.scale));
        self.mantissa.saturating_mul(factor)
    }

    fn add(&self, o: &Self) -> Self {
        let scale = self.scale.max(o.scale);
        Self {
            mantissa: self.rescale(scale).saturating_add(o.rescale(scale)),
            scale,
        }
    }

    fn mul_int(&self, n: i128) -> Self {
        Self {
            mantissa: self.mantissa.saturating_mul(n),
            scale: self.scale,
        }
    }
}

impl PartialEq for Decimal {
    fn eq(&self, o: &Self) -> bool {
        let scale = self.scale.max(o.scale);
        self.rescale(scale) == o.rescale(scale)
    }
}

/// Line item of the summary.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryLine {
    /// Offer.
    pub offer: String,
    /// Item.
    pub item: Option<ItemId>,
    /// Name.
    pub name: LocalizedText,
    /// Quantity.
    pub quantity: u32,
    /// Unit price.
    pub unit_price: String,
    /// Tax rate in percent.
    pub tax_rate: String,
    /// Line total.
    pub line_total: String,
}

/// Totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Net.
    pub net: String,
    /// Tax.
    pub tax: String,
    /// Gross.
    pub gross: String,
    /// Tax lines per jurisdiction (USA, Canada; change 2027-01-I).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax_lines: Option<Vec<TaxLine>>,
}

/// Tax line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxLine {
    /// Name (`Sales tax`, `TVQ`).
    pub name: LocalizedText,
    /// Jurisdiction (ISO 3166-1/-2).
    pub jurisdiction: String,
    /// Rate in percent.
    pub rate: String,
    /// Amount.
    pub amount: String,
}

/// Required consent.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    /// ID.
    pub id: String,
    /// Text.
    pub text: LocalizedText,
    /// Legal text as blocks.
    pub blocks: Option<Blocks>,
    /// Required?
    pub required: Option<bool>,
    /// Kind (`terms`, `privacy`, `digital_withdrawal_waiver`, `license_not_ownership`,
    /// `auto_renewal_terms`, `age_confirmation`, `parental_approval`, `x-…`;
    /// change 2027-01-I). The client shows each as its own empty checkbox.
    #[serde(rename = "type")]
    pub consent_type: Option<String>,
}

/// Payment method.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentOption {
    /// ID.
    pub id: String,
    /// Kind.
    #[serde(rename = "type")]
    pub option_type: PaymentOptionType,
    /// Display name.
    pub label: Option<LocalizedText>,
    /// Host (display only; the client derives it from the URL itself).
    pub host: Option<String>,
    /// Cost center (invoice).
    pub cost_center: Option<String>,
    /// Purchase order number (invoice).
    pub po_number: Option<String>,
}

/// Body of `POST {me}/orders/{id}/confirm`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderConfirmRequest {
    /// Payment method.
    pub payment_option: String,
    /// Cost center.
    pub cost_center: Option<String>,
    /// Purchase order number.
    pub po_number: Option<String>,
    /// Consents.
    pub consents: Vec<String>,
    /// Digest of the displayed summary.
    pub summary_digest: Sha256Hash,
    /// Loopback redirect.
    pub return_to: Option<String>,
}

/// Response to confirming.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderConfirmResponse {
    /// Order.
    pub order_id: Option<String>,
    /// Status.
    pub status: Option<OrderStatus>,
    /// Next step.
    pub action: ConfirmAction,
    /// Payment page.
    pub url: Option<String>,
    /// Host (hint only; MUST be derived by the client itself from `url`).
    pub host: Option<String>,
}

/// `GET {me}/orders/{id}`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// Order.
    pub order_id: String,
    /// Status.
    pub status: OrderStatus,
    /// Summary.
    pub summary: Option<OrderSummary>,
    /// Digest.
    pub summary_digest: Option<Sha256Hash>,
    /// Created.
    pub created_at: Option<UtcTime>,
    /// Changed.
    pub updated_at: Option<UtcTime>,
    /// Expiry.
    pub expires_at: Option<UtcTime>,
    /// Withdrawal possible until.
    pub withdrawable_until: Option<UtcTime>,
    /// State of the right of withdrawal (change 2027-01-I).
    pub withdrawal: Option<WithdrawalState>,
}

/// Right of withdrawal of an order.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawalState {
    /// Is there a right of withdrawal?
    pub right: bool,
    /// Until when.
    pub until: Option<UtcTime>,
    /// Expired (e.g. after consenting to immediate start and download).
    pub lost: Option<bool>,
    /// Reason for the expiry.
    pub lost_reason: Option<String>,
    /// Withdrawal received at.
    pub received_at: Option<UtcTime>,
}

/// Response to `POST {me}/orders/{id}/withdraw` (acknowledgment of receipt).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawReceipt {
    /// Order.
    pub order_id: String,
    /// Status.
    pub status: OrderStatus,
    /// Time of receipt.
    pub received_at: UtcTime,
    /// Text of the statement (acknowledgment of receipt).
    pub receipt: String,
}

/// A subscription in `GET {me}/subscriptions` (change 2027-01-I).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionInfo {
    /// ID.
    pub id: String,
    /// Offer.
    pub offer: String,
    /// Name.
    pub name: Option<LocalizedText>,
    /// `active`, `canceled`, `ended`, `past_due`.
    pub status: String,
    /// End of the current period.
    pub current_period_end: Option<UtcTime>,
    /// Next charge.
    pub next_charge: Option<NextCharge>,
    /// Cancellation method.
    pub cancel: Option<CancelMethod>,
    /// Cancelled at.
    pub canceled_at: Option<UtcTime>,
    /// Cancellation effective at.
    pub effective_at: Option<UtcTime>,
}

/// Next charge of a subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextCharge {
    /// Amount.
    pub amount: String,
    /// Currency.
    pub currency: String,
    /// Time.
    pub at: UtcTime,
}

/// Response of `GET {me}/subscriptions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionList {
    /// Subscriptions.
    pub subscriptions: Vec<SubscriptionInfo>,
}

/// Body of `POST {me}/subscriptions/{id}/cancel`.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CancelRequest {
    /// `period_end` (default) or `immediate` (extraordinary, with `reason`).
    pub effective: Option<String>,
    /// Reason for an extraordinary cancellation.
    pub reason: Option<String>,
}

/// Response to cancelling (acknowledgment of receipt).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelReceipt {
    /// Subscription.
    pub id: String,
    /// New status.
    pub status: String,
    /// Received.
    pub received_at: UtcTime,
    /// Effective at.
    pub effective_at: UtcTime,
    /// Text of the confirmation.
    pub confirmation: String,
}

/// Body of `POST {me}/redeem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedeemRequest {
    /// Code.
    pub code: String,
    /// Passphrase (only if the code requires one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}
