//! Typed errors and their representation as problem details (RFC 9457, spec §9).

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fsip_protocol::problem::PROBLEM_CONTENT_TYPE;
use fsip_protocol::{FsipCode, Problem, UserAction};

/// Error of a dynamic endpoint. Every variant has exactly one `fsip_code`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// 401 `auth_required`: token missing or invalid (reason only in the log).
    #[error("sign-in required: {0}")]
    Unauthorized(String),
    /// 401 `insufficient_user_authentication` with `acr_values` (RFC 9470).
    #[error("stronger sign-in required")]
    StepUp {
        /// Required `acr_values`.
        acr_values: String,
    },
    /// 403 `forbidden`.
    #[error("not entitled: {0}")]
    Forbidden(String),
    /// 403 `entitlement_expired`.
    #[error("entitlement expired")]
    EntitlementExpired,
    /// 403 `entitlement_revoked`: entitlement ended (spec §8 "End of an entitlement").
    #[error("entitlement ended")]
    EntitlementRevoked {
        /// Reason.
        reason: Option<fsip_protocol::EndedReason>,
        /// Time.
        at: Option<fsip_protocol::UtcTime>,
    },
    /// 400 `invalid_request`.
    #[error("malformed request: {0}")]
    InvalidRequest(String),
    /// 400 `version_unsupported`.
    #[error("no common protocol version")]
    VersionUnsupported,
    /// 404 `not_found`.
    #[error("unknown")]
    NotFound,
    /// 409 `already_owned`.
    #[error("already owned")]
    AlreadyOwned,
    /// 409 `price_changed`.
    #[error("price changed")]
    PriceChanged,
    /// 410 `order_expired`.
    #[error("order expired")]
    OrderExpired,
    /// 402 `payment_failed`.
    #[error("payment failed")]
    PaymentFailed,
    /// 429 `rate_limited` with `Retry-After` in seconds.
    #[error("too many requests")]
    RateLimited {
        /// Seconds until the next attempt.
        retry_after: u64,
    },
    /// 503 `maintenance`.
    #[error("maintenance")]
    Maintenance,
    /// 403 `region_blocked` (spec §8, markets).
    #[error("not available in this country")]
    RegionBlocked,
    /// 403 `passphrase_required`.
    #[error("passphrase required")]
    PassphraseRequired,
    /// 403 `passphrase_invalid` (without the number of remaining attempts).
    #[error("wrong passphrase")]
    PassphraseInvalid,
    /// 410 `code_exhausted`.
    #[error("code used up")]
    CodeExhausted,
    /// 410 `code_expired`.
    #[error("code expired or withdrawn")]
    CodeExpired,
    /// 403 `holder_not_allowed`.
    #[error("code not valid for this holder")]
    HolderNotAllowed,
    /// Error of the `admin@1` module (spec §14) with its own code and status; `detail` goes
    /// to the operator's tool (except for 401).
    #[error("{code}: {detail}")]
    Admin {
        /// `fsip_code`, z. B. `rollback`.
        code: &'static str,
        /// HTTP-Status.
        status: u16,
        /// Explanation.
        detail: String,
    },
    /// 500 without an FSIP code: internal error (details only in the log).
    #[error("internal error: {0}")]
    Internal(String),
}

impl ApiError {
    /// Internal error from any source.
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }

    /// FSIP code of the variant.
    pub fn code(&self) -> FsipCode {
        match self {
            Self::Unauthorized(_) => FsipCode::AuthRequired,
            Self::StepUp { .. } => FsipCode::InsufficientUserAuthentication,
            Self::Forbidden(_) => FsipCode::Forbidden,
            Self::EntitlementExpired => FsipCode::EntitlementExpired,
            Self::EntitlementRevoked { .. } => FsipCode::EntitlementRevoked,
            Self::InvalidRequest(_) => FsipCode::InvalidRequest,
            Self::VersionUnsupported => FsipCode::VersionUnsupported,
            Self::NotFound => FsipCode::NotFound,
            Self::AlreadyOwned => FsipCode::AlreadyOwned,
            Self::PriceChanged => FsipCode::PriceChanged,
            Self::OrderExpired => FsipCode::OrderExpired,
            Self::PaymentFailed => FsipCode::PaymentFailed,
            Self::RateLimited { .. } => FsipCode::RateLimited,
            Self::Maintenance => FsipCode::Maintenance,
            Self::RegionBlocked => FsipCode::RegionBlocked,
            Self::PassphraseRequired => FsipCode::PassphraseRequired,
            Self::PassphraseInvalid => FsipCode::PassphraseInvalid,
            Self::CodeExhausted => FsipCode::CodeExhausted,
            Self::CodeExpired => FsipCode::CodeExpired,
            Self::HolderNotAllowed => FsipCode::HolderNotAllowed,
            Self::Admin { code, .. } => FsipCode::Unknown((*code).into()),
            Self::Internal(_) => FsipCode::Unknown("internal_error".into()),
        }
    }

    fn user_action(&self) -> Option<UserAction> {
        match self {
            Self::Unauthorized(_) | Self::HolderNotAllowed => Some(UserAction::Login),
            Self::StepUp { .. } => Some(UserAction::StepUp),
            Self::EntitlementExpired => Some(UserAction::Renew),
            Self::EntitlementRevoked { reason, .. } => Some(match reason {
                Some(
                    fsip_protocol::EndedReason::SubscriptionEnded
                    | fsip_protocol::EndedReason::Expired
                    | fsip_protocol::EndedReason::CourseEnded,
                ) => UserAction::Renew,
                Some(fsip_protocol::EndedReason::TrialEnded) => UserAction::Purchase,
                _ => UserAction::ContactSupport,
            }),
            Self::Forbidden(_) => Some(UserAction::Purchase),
            Self::VersionUnsupported => Some(UserAction::UpdateClient),
            Self::RateLimited { .. } | Self::Maintenance | Self::Internal(_) => {
                Some(UserAction::Retry)
            }
            _ => None,
        }
    }

    /// Problem object without internal details (reasons for 401/500 stay in the log).
    pub fn to_problem(&self) -> Problem {
        let code = self.code();
        let mut p = Problem::new(code, self.title());
        if matches!(self, Self::Internal(_)) {
            p.status = 500;
        }
        if let Self::Admin { status, .. } = self {
            p.status = *status;
        }
        p.detail = match self {
            Self::InvalidRequest(d) => Some(d.clone()),
            Self::Admin { status, detail, .. } if *status != 401 => Some(detail.clone()),
            _ => None,
        };
        p.retryable = Some(matches!(
            self,
            Self::RateLimited { .. } | Self::Maintenance | Self::Internal(_)
        ));
        p.user_action = self.user_action();
        if let Self::EntitlementRevoked { reason, at } = self {
            p.ended_reason = reason.clone();
            p.ended_at = *at;
        }
        p
    }

    fn title(&self) -> &'static str {
        match self {
            Self::Unauthorized(_) => "Sign-in required",
            Self::StepUp { .. } => "Stronger sign-in required",
            Self::Forbidden(_) => "Keine Berechtigung",
            Self::EntitlementExpired => "Entitlement expired",
            Self::EntitlementRevoked { .. } => "Entitlement ended",
            Self::InvalidRequest(_) => "Malformed request",
            Self::VersionUnsupported => "No common protocol version",
            Self::NotFound => "Unknown",
            Self::AlreadyOwned => "Already owned",
            Self::PriceChanged => "Price changed, confirm again",
            Self::OrderExpired => "Order expired",
            Self::PaymentFailed => "Payment failed",
            Self::RateLimited { .. } => "Too many requests",
            Self::Maintenance => "Maintenance",
            Self::RegionBlocked => "Not available in this country",
            Self::PassphraseRequired => "Passphrase required",
            Self::PassphraseInvalid => "Wrong passphrase",
            Self::CodeExhausted => "Code used up",
            Self::CodeExpired => "Code expired or withdrawn",
            Self::HolderNotAllowed => "Code not valid here",
            Self::Admin { status: 401, .. } => "Admin authentication invalid",
            Self::Admin { .. } => "Administration: request rejected",
            Self::Internal(_) => "Internal error",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match &self {
            Self::Internal(e) => tracing::error!(error = %e, "internal error"),
            Self::Unauthorized(e) => tracing::info!(reason = %e, "request rejected"),
            Self::Admin { code, detail, .. } => {
                tracing::warn!(code = %code, reason = %detail, "admin request rejected");
            }
            _ => {}
        }
        let problem = self.to_problem();
        let status =
            StatusCode::from_u16(problem.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let body = serde_json::to_vec(&problem).unwrap_or_default();
        let mut resp = (status, body).into_response();
        let h = resp.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(PROBLEM_CONTENT_TYPE),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        match &self {
            Self::Unauthorized(_) => {
                h.insert(
                    header::WWW_AUTHENTICATE,
                    HeaderValue::from_static(
                        "DPoP algs=\"ES256 EdDSA RS256 PS256\", error=\"invalid_token\"",
                    ),
                );
            }
            Self::StepUp { acr_values } => {
                let v = format!(
                    "DPoP error=\"insufficient_user_authentication\", acr_values=\"{}\"",
                    acr_values.replace('"', "")
                );
                if let Ok(v) = HeaderValue::from_str(&v) {
                    h.insert(header::WWW_AUTHENTICATE, v);
                }
            }
            Self::RateLimited { retry_after } => {
                if let Ok(v) = HeaderValue::from_str(&retry_after.to_string()) {
                    h.insert(header::RETRY_AFTER, v);
                }
            }
            _ => {}
        }
        resp
    }
}

/// Result of a handler.
pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_matches_code() {
        for e in [
            ApiError::Unauthorized(String::new()),
            ApiError::Forbidden(String::new()),
            ApiError::PriceChanged,
            ApiError::RateLimited { retry_after: 1 },
            ApiError::OrderExpired,
        ] {
            assert!(e.to_problem().status_matches_code());
        }
        assert_eq!(ApiError::internal("x").to_problem().status, 500);
    }
}
