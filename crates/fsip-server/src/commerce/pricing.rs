//! Computing an order summary from offers (spec §8): exact in smallest
//! units, tax rounded half up per line item.

use fsip_protocol::orders::{OrderLineRequest, SummaryLine, Totals};
use fsip_protocol::{LocalizedText, OrderSummary, PriceType, Seller, Sha256Hash};

use crate::error::{ApiError, ApiResult};
use crate::store::OfferRecord;

/// Decimal places of a currency (ISO 4217, the common exceptions).
pub fn currency_scale(cur: &str) -> u32 {
    match cur {
        "JPY" | "KRW" | "ISK" | "CLP" | "VND" | "XAF" | "XOF" | "HUF" => 0,
        "BHD" | "KWD" | "OMR" | "JOD" | "TND" => 3,
        _ => 2,
    }
}

/// Decimal string → integer with `scale` decimal places (more places = error).
pub fn parse_scaled(s: &str, scale: u32) -> ApiResult<i128> {
    let bad = || ApiError::internal(format!("invalid amount {s}"));
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if int.is_empty()
        || frac.len() > scale as usize
        || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
    {
        return Err(bad());
    }
    let mut digits = format!("{int}{frac}");
    for _ in frac.len()..scale as usize {
        digits.push('0');
    }
    digits.parse().map_err(|_| bad())
}

/// Integer → decimal string with `scale` places.
pub fn format_scaled(v: i128, scale: u32) -> String {
    let neg = v < 0;
    let s = format!("{:0>width$}", v.unsigned_abs(), width = scale as usize + 1);
    let (i, f) = s.split_at(s.len() - scale as usize);
    let sign = if neg { "-" } else { "" };
    if scale == 0 {
        format!("{sign}{i}")
    } else {
        format!("{sign}{i}.{f}")
    }
}

const RATE_SCALE: u32 = 4;

fn div_round(a: i128, b: i128) -> i128 {
    // round half away from zero for a ≥ 0, b > 0
    (2 * a + b) / (2 * b)
}

/// Tax from an amount in price type `pt` and a rate in percent.
fn tax_of(amount: i128, rate: i128, pt: &PriceType) -> i128 {
    let hundred = 100 * 10i128.pow(RATE_SCALE);
    match pt {
        PriceType::Net => div_round(amount * rate, hundred),
        _ => div_round(amount * rate, hundred + rate),
    }
}

/// Computes the summary. An order has exactly one currency, one
/// price type and one seller.
pub fn build_summary(
    lines: &[OrderLineRequest],
    offers: &[OfferRecord],
) -> ApiResult<OrderSummary> {
    let first = offers
        .first()
        .ok_or_else(|| ApiError::InvalidRequest("lines empty".into()))?;
    let currency = first.offer.price.currency.clone();
    let price_type = first.offer.price.price_type.clone();
    let seller: Seller = first.offer.seller.clone();
    let scale = currency_scale(&currency);
    let (mut sum, mut tax) = (0i128, 0i128);
    let mut out = Vec::with_capacity(lines.len());
    for (l, o) in lines.iter().zip(offers) {
        let p = &o.offer.price;
        if p.currency != currency || p.price_type != price_type || o.offer.seller != seller {
            return Err(ApiError::InvalidRequest(
                "an order needs one currency, one price type and one seller".into(),
            ));
        }
        let unit = parse_scaled(&p.amount, scale)?;
        let total = unit * i128::from(l.quantity);
        let rate = parse_scaled(&o.tax_rate, RATE_SCALE)?;
        sum += total;
        tax += tax_of(total, rate, &price_type);
        out.push(SummaryLine {
            offer: o.offer.id.clone(),
            item: o.offer.item.clone(),
            name: o
                .offer
                .name
                .clone()
                .unwrap_or_else(|| LocalizedText::from(o.offer.id.as_str())),
            quantity: l.quantity,
            unit_price: format_scaled(unit, scale),
            tax_rate: o.tax_rate.clone(),
            line_total: format_scaled(total, scale),
        });
    }
    let (net, gross) = match price_type {
        PriceType::Net => (sum, sum + tax),
        _ => (sum - tax, sum),
    };
    let s = OrderSummary {
        currency,
        price_type,
        lines: out,
        totals: Totals {
            net: format_scaled(net, scale),
            tax: format_scaled(tax, scale),
            gross: format_scaled(gross, scale),
            tax_lines: None,
        },
        seller,
        tax_country: None,
    };
    s.validate_arithmetic().map_err(ApiError::internal)?;
    Ok(s)
}

/// Summary for a buyer country (change 2027-01-I): for net prices (USA, Canada)
/// one tax line per jurisdiction and `tax_country`. The reference server only computes with
/// the offer's fixed rate; real rates per state come from an external service.
pub fn build_summary_for(
    lines: &[OrderLineRequest],
    offers: &[OfferRecord],
    country: Option<&str>,
    region: Option<&str>,
) -> ApiResult<OrderSummary> {
    let mut s = build_summary(lines, offers)?;
    s.tax_country = country.map(str::to_ascii_uppercase);
    if s.price_type == PriceType::Net {
        let jurisdiction = region
            .or(country)
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "XX".into());
        let name = if jurisdiction.starts_with("CA") {
            LocalizedText::from("GST/HST")
        } else {
            LocalizedText::from("Sales tax")
        };
        s.totals.tax_lines = Some(vec![fsip_protocol::orders::TaxLine {
            name,
            jurisdiction,
            rate: offers
                .first()
                .map(|o| o.tax_rate.clone())
                .unwrap_or_default(),
            amount: s.totals.tax.clone(),
        }]);
        s.validate_arithmetic().map_err(ApiError::internal)?;
    }
    Ok(s)
}

/// `summary_digest` over the serialized summary (JCS).
pub fn digest(s: &OrderSummary) -> ApiResult<Sha256Hash> {
    let v = serde_json::to_value(s).map_err(ApiError::internal)?;
    fsip_protocol::orders::summary_digest(&v).map_err(ApiError::internal)
}

/// Total in smallest units (0 = free).
pub fn gross_minor(s: &OrderSummary) -> ApiResult<i128> {
    parse_scaled(&s.totals.gross, currency_scale(&s.currency))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::{Offer, Price};

    fn offer(id: &str, amount: &str) -> OfferRecord {
        OfferRecord {
            offer: Offer {
                id: id.into(),
                item: None,
                name: None,
                price: Price {
                    amount: amount.into(),
                    currency: "EUR".into(),
                    price_type: PriceType::Gross,
                    previous_lowest: None,
                    personalised: None,
                },
                tax_note: None,
                seller: Seller::default(),
                legal: vec![],
                consumer: Some(true),
                subscription: None,
                adult_only: None,
                age_rating: None,
                support_until: None,
                sbom_url: None,
                markets: None,
                markets_exclude: None,
                perpetual: None,
            },
            tax_rate: "19".into(),
            grants: vec![],
            item_kind: None,
            edition: None,
            bundle: Vec::new(),
        }
    }

    #[test]
    fn example_from_the_spec() {
        let s = build_summary(
            &[OrderLineRequest {
                offer: "game-std".into(),
                quantity: 2,
            }],
            &[offer("game-std", "19.99")],
        )
        .unwrap();
        assert_eq!(s.lines[0].line_total, "39.98");
        assert_eq!(
            (
                s.totals.net.as_str(),
                s.totals.tax.as_str(),
                s.totals.gross.as_str()
            ),
            ("33.60", "6.38", "39.98")
        );
    }

    #[test]
    fn net_with_tax_line() {
        let mut o = offer("tool", "10.00");
        o.offer.price.price_type = PriceType::Net;
        o.offer.price.currency = "USD".into();
        o.tax_rate = "7.25".into();
        let s = build_summary_for(
            &[OrderLineRequest {
                offer: "tool".into(),
                quantity: 1,
            }],
            &[o],
            Some("us"),
            Some("US-CA"),
        )
        .unwrap();
        assert_eq!(s.totals.net, "10.00");
        assert_eq!(s.totals.tax, "0.73");
        assert_eq!(s.totals.gross, "10.73");
        let l = &s.totals.tax_lines.as_ref().unwrap()[0];
        assert_eq!(
            (l.jurisdiction.as_str(), l.amount.as_str()),
            ("US-CA", "0.73")
        );
        assert_eq!(s.tax_country.as_deref(), Some("US"));
    }

    #[test]
    fn formatting() {
        assert_eq!(format_scaled(5, 2), "0.05");
        assert_eq!(format_scaled(0, 0), "0");
        assert_eq!(parse_scaled("1.5", 2).unwrap(), 150);
        assert!(parse_scaled("1.555", 2).is_err());
    }
}
