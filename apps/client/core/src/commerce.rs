//! Buying, withdrawing and cancelling in the client (spec §8, change 2027-01-I).
//!
//! * The client shows the summary itself, recomputes `summary_digest` and shows the
//!   required details directly above the button. Every required consent is its own,
//!   empty checkbox. With an active profile the button text comes from the profile (in its
//!   language if the UI does not have it); if a consent required by the profile is missing,
//!   the client blocks the purchase instead of adding it itself.
//! * Withdrawal in two steps without a reason, cancellation with a confirmation page; the client
//!   stores both receipts (with the server's timestamp) locally and
//!   keeps them exportable.
//! * The client never takes money; the UI opens the payment page in the
//!   system browser.

use fsip_protocol::orders::{
    CancelReceipt, CancelRequest, OrderConfirmRequest, OrderConfirmResponse, OrderCreateRequest,
    OrderCreateResponse, OrderLineRequest, SubscriptionList, WithdrawReceipt,
};
use fsip_protocol::{Offer, Order, ServerId};
use serde::{Deserialize, Serialize};

use crate::core::ClientCore;
use crate::error::{ClientError, Result};
use crate::legal::{Applied, ProfileInfo, PurchaseGate};
use crate::net::Transport;
use crate::servers::ServerRecord;
use crate::text::Localizer;

/// Button text: key (`order_with_obligation_to_pay` …) and, with an active profile,
/// the profile's wording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabelView {
    /// Key (UI text `buy.label.<key>` if `text` is missing).
    pub key: String,
    /// Wording from the profile.
    pub text: Option<String>,
    /// Language of the wording.
    pub lang: Option<String>,
}

/// Summary line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckoutLine {
    /// Name.
    pub name: String,
    /// Quantity.
    pub quantity: u32,
    /// Unit price.
    pub unit_price: String,
    /// Total.
    pub line_total: String,
}

/// Tax line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaxLineView {
    /// Name.
    pub name: String,
    /// Region.
    pub jurisdiction: String,
    /// Rate in percent.
    pub rate: String,
    /// Amount.
    pub amount: String,
}

/// Consent (own checkbox, never pre-ticked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConsentView {
    /// ID.
    pub id: String,
    /// Server text.
    pub text: String,
    /// Art (`digital_withdrawal_waiver`, `license_not_ownership` …).
    pub kind: Option<String>,
    /// Required.
    pub required: bool,
}

/// Seller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SellerView {
    /// Name.
    pub name: String,
    /// Address.
    pub address: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
    /// VAT ID.
    pub vat_id: Option<String>,
}

/// Payment method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaymentView {
    /// ID.
    pub id: String,
    /// `hosted_url`, `free`, `invoice`.
    pub kind: String,
}

/// Summary before placing a binding order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckoutView {
    /// Store.
    pub server_id: String,
    /// Order.
    pub order_id: String,
    /// Expiry.
    pub expires_at: String,
    /// Currency.
    pub currency: String,
    /// Prices excluding tax.
    pub net: bool,
    /// Line items.
    pub lines: Vec<CheckoutLine>,
    /// Net.
    pub total_net: String,
    /// Tax.
    pub total_tax: String,
    /// Gross (to pay).
    pub total_gross: String,
    /// Tax lines.
    pub tax_lines: Vec<TaxLineView>,
    /// Country of taxation if it differs from the user's own.
    pub tax_country_differs: Option<String>,
    /// Seller.
    pub seller: SellerView,
    /// Required details directly before the button.
    pub pre_contract: Vec<String>,
    /// Consents.
    pub consents: Vec<ConsentView>,
    /// Payment methods.
    pub payment_options: Vec<PaymentView>,
    /// Button text.
    pub confirm: LabelView,
    /// Block and notices per profile.
    pub gate: PurchaseGate,
    /// Profile of the user's own country.
    pub profile: Option<ProfileInfo>,
}

/// Result of confirming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfirmView {
    /// `hosted_url`, `none`, `pending_approval`.
    pub action: String,
    /// Payment page (system browser).
    pub url: Option<String>,
    /// Host, derived from the address by the client itself (spec §8.6).
    pub host: Option<String>,
    /// Status.
    pub status: Option<String>,
}

/// Withdrawal button of an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WithdrawalView {
    /// Show the button (right exists, period running, not expired).
    pub available: bool,
    /// Deadline.
    pub until: Option<String>,
    /// First step (e.g. "Vertrag widerrufen" in the DE profile).
    pub label: LabelView,
    /// Confirmation (e.g. "Widerruf bestätigen").
    pub confirm_label: LabelView,
    /// Receipt (if already withdrawn).
    pub received_at: Option<String>,
}

/// An order in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderView {
    /// Order.
    pub order_id: String,
    /// Status.
    pub status: String,
    /// Names of the line items.
    pub name: String,
    /// Amount.
    pub total: String,
    /// Currency.
    pub currency: String,
    /// Created.
    pub created_at: Option<String>,
    /// Withdrawal.
    pub withdrawal: WithdrawalView,
}

/// A subscription in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubscriptionView {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Status.
    pub status: String,
    /// End of the period.
    pub period_end: Option<String>,
    /// Next charge (amount, currency, time).
    pub next_charge: Option<(String, String, String)>,
    /// Cancellation effective as of.
    pub effective_at: Option<String>,
    /// Can be cancelled in the client.
    pub cancel_in_client: bool,
    /// Cancellation on the web (`https`).
    pub cancel_url: Option<String>,
    /// Button (e.g. "Verträge hier kündigen").
    pub cancel_label: LabelView,
    /// Confirmation (e.g. "jetzt kündigen").
    pub cancel_confirm_label: LabelView,
}

/// Stored receipt (withdrawal or cancellation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredReceipt {
    /// `withdrawal` or `cancellation`.
    pub kind: String,
    /// Store.
    pub server_id: String,
    /// Store name.
    pub store: String,
    /// Order or subscription.
    pub id: String,
    /// Received according to the server (RFC 3339).
    pub received_at: String,
    /// Effective as of (cancellation).
    pub effective_at: Option<String>,
    /// Text of the server's confirmation.
    pub text: String,
}

const RECEIPTS_KEY: &str = "receipts";

fn idempotency_key() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn label(applied: Option<&Applied>, key: &str, value: Option<fsip_profiles::Label>) -> LabelView {
    let active = applied.is_some_and(Applied::active);
    let value = value.filter(|_| active);
    LabelView {
        key: key.into(),
        lang: value.as_ref().map(|v| v.lang.clone()),
        text: value.map(|v| v.text),
    }
}

/// Reads a problem (RFC 9457) and turns it into an error for the UI.
fn problem(status: u16, body: &[u8], url: &str) -> ClientError {
    let p: Option<fsip_protocol::Problem> = serde_json::from_slice(body).ok();
    match p.as_ref().map(|p| p.fsip_code.to_string()).as_deref() {
        Some("region_blocked") => ClientError::Blocked("not available in your country".into()),
        Some("already_owned") => ClientError::State("already owned".into()),
        Some("price_changed") => {
            ClientError::State("price changed, check the summary again".into())
        }
        Some("order_expired") => ClientError::State("order expired, start again".into()),
        Some("not_found") => ClientError::NotFound("order".into()),
        _ => ClientError::Fetch(fsip_delivery::FetchError::Status {
            status,
            url: url.to_owned(),
        }),
    }
}

impl<T: Transport> ClientCore<T> {
    fn commerce_record(&self, id: &ServerId) -> Result<ServerRecord> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("commerce") {
            return Err(ClientError::Unsupported(
                "this store sells nothing in the client".into(),
            ));
        }
        Ok(rec)
    }

    async fn me_json(
        &self,
        rec: &ServerRecord,
        method: &'static str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<Vec<u8>> {
        let key = (method == "POST").then(idempotency_key);
        let json = body
            .map(|b| serde_json::to_vec(&b))
            .transpose()
            .map_err(|e| ClientError::Protocol(e.into()))?;
        let resp = self
            .me_send(rec, method, path, json, key.as_deref())
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(problem(resp.status, &resp.body, path));
        }
        Ok(resp.body)
    }

    /// Offer `GET {pub}/offers/{id}` (public).
    pub async fn offer(&self, id: &ServerId, offer_id: &str) -> Result<Offer> {
        let rec = self.commerce_record(id)?;
        let loc =
            fsip_delivery::ServerLocations::new(&rec.origin, &rec.manifest.endpoints_or_default());
        let url = format!("{}/offers/{}", loc.public, fsip_admin_enc(offer_id));
        self.policy.check_transport(&url)?;
        self.policy.check_reference(rec.zone, &url)?;
        let resp = self
            .transport
            .request(rec.zone, fsip_auth::http::HttpRequest::get(url.clone()))
            .await?;
        if resp.status != 200 {
            return Err(problem(resp.status, &resp.body, &url));
        }
        serde_json::from_slice(&resp.body).map_err(|e| ClientError::Protocol(e.into()))
    }

    /// Create an order and build the summary (`POST {me}/orders`).
    pub async fn start_order(&self, id: &ServerId, offer_id: &str) -> Result<CheckoutView> {
        let rec = self.commerce_record(id)?;
        let langs = self.languages();
        let l = Localizer::new(&langs);
        let applied = self.applied_profile(rec.manifest.legal.as_ref());
        let country = self.country();
        let collects = applied
            .as_ref()
            .map(|a| a.profile.client_collects())
            .unwrap_or_default();
        let region = self
            .region()
            .filter(|_| collects.iter().any(|c| c.starts_with("region")));
        let req = OrderCreateRequest {
            lines: vec![OrderLineRequest {
                offer: offer_id.to_owned(),
                quantity: 1,
            }],
            country: Some(country.clone()),
            region: region.clone(),
            postal_code: None,
        };
        let body = self
            .me_json(
                &rec,
                "POST",
                "orders",
                Some(serde_json::to_value(&req).map_err(|e| ClientError::Protocol(e.into()))?),
            )
            .await?;
        // Spec §8.3: recompute the digest over the received `summary` ourselves.
        if !OrderCreateResponse::verify_digest_from_raw(&body)? {
            return Err(ClientError::Protocol(
                fsip_protocol::ProtocolError::Invalid(
                    "summary_digest does not match the summary".into(),
                ),
            ));
        }
        let o: OrderCreateResponse =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        o.summary.validate_arithmetic()?;
        let subscription = o.confirm_label.to_string() == "subscribe_with_obligation_to_pay";
        let paid = o
            .summary
            .totals
            .gross
            .bytes()
            .any(|b| (b'1'..=b'9').contains(&b));
        let legal = rec.manifest.legal.as_ref();
        let conds = crate::legal::client_conditions(
            legal,
            crate::legal::is_public(&rec.manifest),
            paid,
            None,
            subscription,
        );
        let price = fsip_protocol::Price {
            amount: o.summary.totals.gross.clone(),
            currency: o.summary.currency.clone(),
            price_type: o.summary.price_type.clone(),
            previous_lowest: None,
            personalised: None,
        };
        let mut gate = crate::legal::purchase_gate(applied.as_ref(), legal, Some(&price), &conds);
        // Spec §4.3.3: required consents that the server does not request → block.
        if let Some(a) = applied.as_ref().filter(|a| a.active() && paid) {
            let has = |t: &str| {
                o.consents
                    .iter()
                    .any(|c| c.consent_type.as_deref() == Some(t))
            };
            let w = a.profile.withdrawal(&langs);
            let mut missing = None;
            if !subscription && a.profile.withdrawal_right() {
                if let Some(t) = w.waiver_consent_type.as_deref() {
                    if !has(t) {
                        missing = Some("waiver_missing");
                    }
                }
            }
            if let Some(d) = a.profile.license_disclosure(&langs) {
                let here = region
                    .as_deref()
                    .is_some_and(|r| d.regions.iter().any(|x| x.eq_ignore_ascii_case(r)));
                if here && !subscription && !has(&d.consent_type) {
                    missing = Some("license_missing");
                }
            }
            if let Some(m) = missing {
                if a.info.stale {
                    gate.notes.push(m.to_owned());
                } else if gate.blocked.is_none() {
                    gate.blocked = Some(m.to_owned());
                }
            }
        }
        let key = o.confirm_label.to_string();
        let confirm = label(
            applied.as_ref(),
            &key,
            applied
                .as_ref()
                .and_then(|a| a.profile.confirm_label(&key, &langs)),
        );
        let s = &o.summary;
        Ok(CheckoutView {
            server_id: id.to_string(),
            order_id: o.order_id.clone(),
            expires_at: o.expires_at.to_string(),
            currency: s.currency.clone(),
            net: s.price_type == fsip_protocol::PriceType::Net,
            lines: s
                .lines
                .iter()
                .map(|x| CheckoutLine {
                    name: l.text(&x.name),
                    quantity: x.quantity,
                    unit_price: x.unit_price.clone(),
                    line_total: x.line_total.clone(),
                })
                .collect(),
            total_net: s.totals.net.clone(),
            total_tax: s.totals.tax.clone(),
            total_gross: s.totals.gross.clone(),
            tax_lines: s
                .totals
                .tax_lines
                .iter()
                .flatten()
                .map(|t| TaxLineView {
                    name: l.text(&t.name),
                    jurisdiction: t.jurisdiction.clone(),
                    rate: t.rate.clone(),
                    amount: t.amount.clone(),
                })
                .collect(),
            tax_country_differs: s
                .tax_country
                .clone()
                .filter(|c| !c.eq_ignore_ascii_case(&country)),
            seller: SellerView {
                name: s.seller.name.clone(),
                address: s.seller.address.clone(),
                email: s.seller.email.clone(),
                vat_id: s.seller.vat_id.clone(),
            },
            pre_contract: o
                .pre_contract
                .iter()
                .flatten()
                .map(|p| l.text(&p.text))
                .collect(),
            consents: o
                .consents
                .iter()
                .map(|c| ConsentView {
                    id: c.id.clone(),
                    text: l.text(&c.text),
                    kind: c.consent_type.clone(),
                    required: c.required.unwrap_or(false),
                })
                .collect(),
            payment_options: o
                .payment_options
                .iter()
                .map(|p| PaymentView {
                    id: p.id.clone(),
                    kind: p.option_type.to_string(),
                })
                .collect(),
            confirm,
            gate,
            profile: applied.map(|a| a.info),
        })
    }

    /// Place the binding order (`POST {me}/orders/{id}/confirm`). The client fetches the
    /// digest from the server again and checks it against the displayed summary.
    pub async fn confirm_order(
        &self,
        id: &ServerId,
        order_id: &str,
        payment_option: &str,
        consents: Vec<String>,
        return_to: Option<String>,
    ) -> Result<ConfirmView> {
        let rec = self.commerce_record(id)?;
        let order: Order = serde_json::from_slice(
            &self
                .me_json(
                    &rec,
                    "GET",
                    &format!("orders/{}", fsip_admin_enc(order_id)),
                    None,
                )
                .await?,
        )
        .map_err(|e| ClientError::Protocol(e.into()))?;
        let digest = order
            .summary_digest
            .ok_or_else(|| ClientError::State("order has no summary".into()))?;
        let req = OrderConfirmRequest {
            payment_option: payment_option.to_owned(),
            cost_center: None,
            po_number: None,
            consents,
            summary_digest: digest,
            return_to,
        };
        let body = self
            .me_json(
                &rec,
                "POST",
                &format!("orders/{}/confirm", fsip_admin_enc(order_id)),
                Some(serde_json::to_value(&req).map_err(|e| ClientError::Protocol(e.into()))?),
            )
            .await?;
        let r: OrderConfirmResponse =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        // Always derive the host from the address ourselves (spec §8.6); transport like any address
        // per policy (HTTP only locally and only with permission).
        let url = r.url.filter(|u| self.policy.check_transport(u).is_ok());
        Ok(ConfirmView {
            action: r.action.to_string(),
            host: url
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .and_then(|u| u.host_str().map(str::to_owned)),
            url,
            status: r.status.map(|s| s.to_string()),
        })
    }

    /// Orders with a withdrawal button (`GET {me}/orders`).
    pub async fn orders(&self, id: &ServerId) -> Result<Vec<OrderView>> {
        #[derive(Deserialize)]
        struct List {
            orders: Vec<Order>,
        }
        let rec = self.commerce_record(id)?;
        let langs = self.languages();
        let l = Localizer::new(&langs);
        let applied = self.applied_profile(rec.manifest.legal.as_ref());
        let w = applied.as_ref().map(|a| a.profile.withdrawal(&langs));
        let f = w.as_ref().and_then(|w| w.function.clone());
        let list: List = serde_json::from_slice(&self.me_json(&rec, "GET", "orders", None).await?)
            .map_err(|e| ClientError::Protocol(e.into()))?;
        let now = self.now();
        let receipts = self.receipts();
        // Do not show orders that were never confirmed (summary opened and discarded).
        Ok(list
            .orders
            .into_iter()
            .filter(|o| {
                !matches!(
                    o.status,
                    fsip_protocol::OrderStatus::Created | fsip_protocol::OrderStatus::Expired
                )
            })
            .map(|o| {
                let ws = o.withdrawal.clone();
                let until = ws.as_ref().and_then(|w| w.until).or(o.withdrawable_until);
                let received = ws
                    .as_ref()
                    .and_then(|w| w.received_at)
                    .map(|t| t.to_string())
                    .or_else(|| {
                        receipts
                            .iter()
                            .find(|r| r.kind == "withdrawal" && r.id == o.order_id)
                            .map(|r| r.received_at.clone())
                    });
                let available = ws.as_ref().is_some_and(|w| w.right && w.lost != Some(true))
                    && until.is_some_and(|u| u.unix() > now)
                    && received.is_none();
                let (name, total, currency) = o
                    .summary
                    .as_ref()
                    .map(|s| {
                        (
                            s.lines
                                .iter()
                                .map(|x| l.text(&x.name))
                                .collect::<Vec<_>>()
                                .join(", "),
                            s.totals.gross.clone(),
                            s.currency.clone(),
                        )
                    })
                    .unwrap_or_default();
                OrderView {
                    order_id: o.order_id.clone(),
                    status: o.status.to_string(),
                    name,
                    total,
                    currency,
                    created_at: o.created_at.map(|t| t.to_string()),
                    withdrawal: WithdrawalView {
                        available,
                        until: until.map(|t| t.to_string()),
                        label: label(
                            applied.as_ref(),
                            "withdraw",
                            f.as_ref().and_then(|f| f.label.clone()),
                        ),
                        confirm_label: label(
                            applied.as_ref(),
                            "withdraw_confirm",
                            f.as_ref().and_then(|f| f.confirm_label.clone()),
                        ),
                        received_at: received,
                    },
                }
            })
            .collect())
    }

    /// Send a withdrawal (second step; no reason). The receipt with the
    /// server's time is stored locally.
    pub async fn withdraw(&self, id: &ServerId, order_id: &str) -> Result<StoredReceipt> {
        let rec = self.commerce_record(id)?;
        let body = self
            .me_json(
                &rec,
                "POST",
                &format!("orders/{}/withdraw", fsip_admin_enc(order_id)),
                Some(serde_json::json!({})),
            )
            .await?;
        let r: WithdrawReceipt =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        let l = Localizer::new(&self.languages());
        let stored = StoredReceipt {
            kind: "withdrawal".into(),
            server_id: id.to_string(),
            store: l.text(&rec.manifest.server.name),
            id: r.order_id.clone(),
            received_at: r.received_at.to_string(),
            effective_at: None,
            text: r.receipt,
        };
        self.keep_receipt(&stored)?;
        Ok(stored)
    }

    /// Subscriptions with a cancellation button (`GET {me}/subscriptions`).
    pub async fn subscriptions(&self, id: &ServerId) -> Result<Vec<SubscriptionView>> {
        let rec = self.commerce_record(id)?;
        let langs = self.languages();
        let l = Localizer::new(&langs);
        let applied = self.applied_profile(rec.manifest.legal.as_ref());
        let f = applied
            .as_ref()
            .and_then(|a| a.profile.cancel_function(&langs));
        let list: SubscriptionList =
            serde_json::from_slice(&self.me_json(&rec, "GET", "subscriptions", None).await?)
                .map_err(|e| ClientError::Protocol(e.into()))?;
        let web = rec
            .manifest
            .legal
            .as_ref()
            .and_then(|lg| lg.cancel_url.clone());
        Ok(list
            .subscriptions
            .into_iter()
            .map(|s| {
                let method = s
                    .cancel
                    .as_ref()
                    .map(|c| c.method.as_str())
                    .unwrap_or("in_client");
                SubscriptionView {
                    name: s
                        .name
                        .as_ref()
                        .map(|n| l.text(n))
                        .unwrap_or_else(|| s.offer.clone()),
                    status: s.status.clone(),
                    period_end: s.current_period_end.map(|t| t.to_string()),
                    next_charge: s
                        .next_charge
                        .as_ref()
                        .map(|n| (n.amount.clone(), n.currency.clone(), n.at.to_string())),
                    effective_at: s.effective_at.map(|t| t.to_string()),
                    cancel_in_client: method == "in_client" && s.status == "active",
                    cancel_url: s
                        .cancel
                        .as_ref()
                        .and_then(|c| c.url.clone())
                        .or_else(|| web.clone())
                        .filter(|u| crate::legal::https_host(u).is_some()),
                    cancel_label: label(
                        applied.as_ref(),
                        "cancel",
                        f.as_ref().and_then(|f| f.label.clone()),
                    ),
                    cancel_confirm_label: label(
                        applied.as_ref(),
                        "cancel_confirm",
                        f.as_ref().and_then(|f| f.confirm_label.clone()),
                    ),
                    id: s.id,
                }
            })
            .collect())
    }

    /// Cancel a subscription (after the confirmation page; at the end of the period).
    pub async fn cancel_subscription(&self, id: &ServerId, sub_id: &str) -> Result<StoredReceipt> {
        let rec = self.commerce_record(id)?;
        let req = CancelRequest {
            effective: Some("period_end".into()),
            reason: None,
        };
        let body = self
            .me_json(
                &rec,
                "POST",
                &format!("subscriptions/{}/cancel", fsip_admin_enc(sub_id)),
                Some(serde_json::to_value(&req).map_err(|e| ClientError::Protocol(e.into()))?),
            )
            .await?;
        let r: CancelReceipt =
            serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.into()))?;
        let l = Localizer::new(&self.languages());
        let stored = StoredReceipt {
            kind: "cancellation".into(),
            server_id: id.to_string(),
            store: l.text(&rec.manifest.server.name),
            id: r.id.clone(),
            received_at: r.received_at.to_string(),
            effective_at: Some(r.effective_at.to_string()),
            text: r.confirmation,
        };
        self.keep_receipt(&stored)?;
        Ok(stored)
    }

    fn keep_receipt(&self, r: &StoredReceipt) -> Result<()> {
        let mut all = self.receipts();
        if !all
            .iter()
            .any(|x| x.kind == r.kind && x.id == r.id && x.server_id == r.server_id)
        {
            all.push(r.clone());
        }
        self.db.put_setting(RECEIPTS_KEY, &all)
    }

    /// Stored receipts (newest last).
    pub fn receipts(&self) -> Vec<StoredReceipt> {
        self.db
            .setting::<Vec<StoredReceipt>>(RECEIPTS_KEY)
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Receipts as JSON for saving ("Export receipts").
    pub fn export_receipts(&self) -> Result<String> {
        serde_json::to_string_pretty(&self.receipts()).map_err(|e| ClientError::Protocol(e.into()))
    }
}

/// Percent-encoding for a path segment.
fn fsip_admin_enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
