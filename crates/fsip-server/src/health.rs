//! `GET {pub}/health` (profile `health`, spec §9).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use fsip_protocol::{Health, HealthState};

use crate::context::Ctx;
use crate::error::ApiResult;

/// Returns the health of the services. Services the server does not offer are missing.
pub trait HealthProbe: Send + Sync {
    /// Health per service.
    fn services(&self, ctx: &crate::context::FsipContext) -> BTreeMap<String, HealthState>;
}

/// Default: the catalog (static) is `ok`; entitlements/commerce check the storage.
#[derive(Debug, Clone, Default)]
pub struct DefaultHealth {
    /// Offer commerce?
    pub commerce: bool,
}

impl HealthProbe for DefaultHealth {
    fn services(&self, ctx: &crate::context::FsipContext) -> BTreeMap<String, HealthState> {
        let db = if ctx.stores.entitlements.get("\u{0}health").is_ok() {
            HealthState::Ok
        } else {
            HealthState::Down
        };
        let mut m = BTreeMap::from([
            ("catalog".to_owned(), HealthState::Ok),
            ("auth".to_owned(), HealthState::Ok),
            ("content".to_owned(), db.clone()),
        ]);
        if self.commerce {
            m.insert("commerce".into(), db);
        }
        m
    }
}

fn rank(s: &HealthState) -> u8 {
    match s {
        HealthState::Ok => 0,
        HealthState::Degraded => 1,
        _ => 2,
    }
}

/// Handler.
pub async fn get_health(State(ctx): State<Ctx>) -> ApiResult<Json<Health>> {
    let services = ctx.health.services(&ctx);
    let status = services
        .values()
        .max_by_key(|s| rank(s))
        .cloned()
        .unwrap_or(HealthState::Ok);
    Ok(Json(Health {
        status,
        checked_at: ctx.now_utc(),
        services,
    }))
}
