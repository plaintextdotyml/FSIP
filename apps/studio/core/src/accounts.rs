//! Accounts: grant and revoke rights, redeem codes, reports (DSA),
//! statistics – via `admin@1`, with no personal data in the statistics.

use fsip_admin::proto::{
    CodeGrants, CodeItemGrant, EntitlementsView, GrantRequest, RedeemBatchView, RedeemCodesRequest,
    RedeemRevokeRequest, RedeemRevokeResponse, ReportList, ReportUpdate, ReportView, Stats,
};
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, invalid};

impl Studio {
    /// Rights of an account.
    pub async fn account(&self, sub: &str) -> Result<EntitlementsView> {
        if sub.trim().is_empty() {
            return Err(invalid("account missing").with("field", "sub"));
        }
        Ok(self.client().await?.entitlements(sub.trim()).await?)
    }

    /// Grant a right.
    pub async fn grant(
        &self,
        sub: &str,
        item: &str,
        valid_until: Option<String>,
    ) -> Result<EntitlementsView> {
        let req = GrantRequest {
            grant: vec!["download".into()],
            source: "gift".into(),
            channels: Vec::new(),
            valid_until: valid_until.filter(|v| !v.trim().is_empty()),
        };
        Ok(self
            .client()
            .await?
            .grant(sub.trim(), item.trim(), &req)
            .await?)
    }

    /// End a right.
    pub async fn revoke(&self, sub: &str, item: &str, reason: &str) -> Result<EntitlementsView> {
        Ok(self
            .client()
            .await?
            .revoke(sub.trim(), item.trim(), reason)
            .await?)
    }

    /// Create redeem codes ("Codes" tab). The codes and links exist only in
    /// this response; Studio does not store them.
    pub async fn codes_create(&self, f: CodesForm) -> Result<CodesCreated> {
        if f.item.trim().is_empty() {
            return Err(invalid("item missing").with("field", "item"));
        }
        if !(1..=1000).contains(&f.count) {
            return Err(invalid("1 to 1000 codes").with("field", "count"));
        }
        if !(1..=100_000).contains(&f.uses) {
            return Err(invalid("uses 1 to 100000").with("field", "uses"));
        }
        let pass = f
            .passphrase
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty());
        if pass.is_some_and(|p| p.chars().count() < 8) {
            return Err(invalid("passphrase too short").with("field", "passphrase"));
        }
        let end_of_day = |d: &Option<String>| {
            d.as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(|d| {
                    if d.len() == 10 {
                        format!("{d}T23:59:59Z")
                    } else {
                        d.to_owned()
                    }
                })
        };
        let mut req = RedeemCodesRequest::simple(f.item.trim(), f.count);
        req.label = f.label.trim().chars().take(80).collect();
        // `space:<name>`: code for an access area of tier "Server".
        let grants = match f.item.trim().strip_prefix("space:") {
            Some(name) => {
                let id = self
                    .with(|o| {
                        let a = fsip_cli::access::AccessFile::load(&o.p)?;
                        let s = a.space(name)?;
                        if s.tier != fsip_cli::access::Tier::Server {
                            return Err(
                                invalid("codes only for server-tier areas").with("field", "item")
                            );
                        }
                        Ok(s.id.clone())
                    })
                    .await?;
                CodeGrants {
                    items: Vec::new(),
                    spaces: vec![id],
                }
            }
            None => CodeGrants {
                items: vec![CodeItemGrant {
                    item: f.item.trim().to_owned(),
                    grant: vec!["download".into()],
                }],
                spaces: Vec::new(),
            },
        };
        req.grants = Some(grants);
        req.max_redemptions = f.uses;
        req.redeem_until = end_of_day(&f.redeem_until);
        req.valid_until = end_of_day(&f.valid_until);
        req.valid_for_days = f.valid_for_days.filter(|d| *d > 0);
        req.passphrase = pass.map(str::to_owned);
        let r = self.client().await?.redeem_codes(&req).await?;
        let (origin, sid) = self
            .with(|o| {
                let s = crate::project::summary(o)?;
                Ok((s.origins.first().cloned(), s.server_id))
            })
            .await?;
        let url = origin.map(|o| {
            if o.contains("://") {
                o
            } else {
                format!("https://{o}")
            }
        });
        let links: Vec<String> = r
            .codes
            .iter()
            .filter_map(|c| {
                url.as_deref()
                    .and_then(|u| fsip_admin::words::code_link(u, Some(&sid), c))
            })
            .collect();
        let mut csv = String::from("code,link\n");
        for (i, c) in r.codes.iter().enumerate() {
            csv.push_str(c);
            csv.push(',');
            csv.push_str(links.get(i).map(String::as_str).unwrap_or(""));
            csv.push('\n');
        }
        Ok(CodesCreated {
            batch: r.batch,
            codes: r.codes,
            links,
            csv,
        })
    }

    /// Batches with counters (never the codes).
    pub async fn codes_list(&self) -> Result<Vec<RedeemBatchView>> {
        Ok(self.client().await?.redeem_batches().await?.batches)
    }

    /// Revoke a batch, optionally with the granted rights.
    pub async fn codes_revoke(
        &self,
        batch: &str,
        end_rights: bool,
    ) -> Result<RedeemRevokeResponse> {
        Ok(self
            .client()
            .await?
            .redeem_revoke(
                batch,
                &RedeemRevokeRequest {
                    end_rights,
                    code: None,
                },
            )
            .await?)
    }

    /// Passphrase of five words ("Generate").
    pub fn generate_passphrase() -> String {
        fsip_admin::words::passphrase(5)
    }

    /// Reports.
    pub async fn reports(&self) -> Result<ReportList> {
        Ok(self.client().await?.reports().await?)
    }

    /// Handle a report.
    pub async fn update_report(
        &self,
        id: &str,
        status: &str,
        decision: Option<String>,
    ) -> Result<ReportView> {
        Ok(self
            .client()
            .await?
            .update_report(
                id,
                &ReportUpdate {
                    status: status.to_owned(),
                    decision: decision.filter(|d| !d.trim().is_empty()),
                    action: None,
                    ground: None,
                    reference: None,
                },
            )
            .await?)
    }

    /// Statistics.
    pub async fn stats(&self) -> Result<Stats> {
        Ok(self.client().await?.stats().await?)
    }
}

/// "New codes" form.
#[derive(Debug, Clone, Deserialize)]
pub struct CodesForm {
    /// Label.
    #[serde(default)]
    pub label: String,
    /// Content.
    pub item: String,
    /// Number of codes.
    pub count: u32,
    /// Redemptions per code.
    #[serde(default = "one")]
    pub uses: u32,
    /// Redeem until (date).
    #[serde(default)]
    pub redeem_until: Option<String>,
    /// Access until (date).
    #[serde(default)]
    pub valid_until: Option<String>,
    /// Access for days after redemption.
    #[serde(default)]
    pub valid_for_days: Option<u32>,
    /// Passphrase.
    #[serde(default)]
    pub passphrase: Option<String>,
}

fn one() -> u32 {
    1
}

/// Result: codes and links, visible only once.
#[derive(Debug, Clone, Serialize)]
pub struct CodesCreated {
    /// Batch.
    pub batch: String,
    /// Codes.
    pub codes: Vec<String>,
    /// Links `fsip://…/unlock#c1.…` (empty without a store address).
    pub links: Vec<String>,
    /// CSV for a shop (`code,link`).
    pub csv: String,
}
