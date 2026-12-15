//! Server manifest `/.well-known/fsip.json` (spec §4) and the `legal` block (spec §10).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;

use crate::common::{OneOrMany, Seller};
use crate::enums::{AuthMethod, AuthRequiredFor, ContentKind, ServerAccess};
use crate::hash::{ServerId, Sha256Hash};
use crate::text::LocalizedText;
use crate::time::UtcTime;
use crate::version::{ClientCapabilities, Compatibility, check_compatibility};

/// Content of the DSSE envelope at `/.well-known/fsip.json` (type `server`, role `targets`).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerManifest {
    /// Supported spec versions.
    pub fsip: Vec<String>,
    /// Version of the file.
    pub version: u64,
    /// Expiry (present in the schema, not named in the spec table).
    pub expires: Option<UtcTime>,
    /// Display details.
    pub server: ServerInfo,
    /// Server ID (`sha256:` of the payload of `root/1.json`).
    pub id: ServerId,
    /// Profiles → version.
    #[serde(default)]
    pub profiles: BTreeMap<String, u32>,
    /// Required profiles `name@version`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Base URLs.
    pub endpoints: Option<Endpoints>,
    /// Sign-in (required with the `auth` profile).
    pub auth: Option<AuthConfig>,
    /// Access.
    pub access: Option<ServerAccess>,
    /// Offered item kinds.
    pub content_kinds: Option<Vec<ContentKind>>,
    /// Legal details (spec §10).
    pub legal: Option<Legal>,
    /// Telemetry (required with the `telemetry` profile).
    pub telemetry: Option<Telemetry>,
    /// Limits for `cloud_saves@1`.
    pub cloud_saves: Option<CloudSavesLimits>,
    /// New address after a move (spec §4).
    pub moved_to: Option<String>,
    /// Attestations for the whole server (spec §11), DSSE envelopes.
    pub attestations: Option<Vec<serde_json::Value>>,
    /// Delivery hints (spec §4 `delivery`, MAY).
    pub delivery: Option<Delivery>,
    /// Market rules and unlocked high-risk countries *(change 2027-01-I)*.
    pub markets: Option<crate::markets::MarketsBlock>,
    /// User feedback (`feedback@1`, spec §16).
    pub feedback: Option<crate::feedback::FeedbackManifest>,
    /// `public` (default) or `login` (`realms@1`, change 2027-01-E).
    pub catalog_access: Option<String>,
    /// Delivery of the `members` area (`realms@1`).
    pub realms: Option<crate::spaces::RealmsConfig>,
}

/// Delivery hints (spec §4): how much load the server can take and whether
/// `{chunks}` answers range requests.
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    /// Maximum number of concurrent fetches per host (1 to 32).
    pub max_parallel: Option<u8>,
    /// `{chunks}` answers `Range: bytes` (RFC 9110).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub range: bool,
}

/// Fetches per host when the server says nothing (spec §4 `delivery`).
pub const DEFAULT_MAX_PARALLEL: u8 = 4;
/// Upper limit for `delivery.max_parallel`.
pub const MAX_PARALLEL_LIMIT: u8 = 32;

impl Delivery {
    /// Effective number of concurrent fetches per host: the server's value in 1..=32,
    /// otherwise 4.
    pub fn parallel(this: Option<&Self>) -> u8 {
        this.and_then(|d| d.max_parallel)
            .map(|n| n.clamp(1, MAX_PARALLEL_LIMIT))
            .unwrap_or(DEFAULT_MAX_PARALLEL)
    }
}

impl ServerManifest {
    /// Checks the version and `requires` against the client's capabilities.
    pub fn compatibility(&self, client: &ClientCapabilities) -> Compatibility {
        check_compatibility(&self.fsip, &self.requires, client)
    }

    /// Does the server offer the profile?
    pub fn has_profile(&self, name: &str) -> bool {
        self.profiles.contains_key(name)
    }

    /// Catalog only after sign-in (`catalog_access: login`)?
    pub fn login_catalog(&self) -> bool {
        self.catalog_access.as_deref() == Some("login")
    }

    /// Delivery mode of the area: `token` (default) or `grant`.
    pub fn realm_delivery(&self) -> &str {
        self.realms
            .as_ref()
            .and_then(|r| r.delivery.as_deref())
            .unwrap_or("token")
    }

    /// Base URLs with defaults (spec §3).
    pub fn endpoints_or_default(&self) -> Endpoints {
        self.endpoints.clone().unwrap_or_default()
    }
}

/// Display details of the server.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Name.
    pub name: LocalizedText,
    /// Icon (Asset-Hash).
    pub icon: Option<Sha256Hash>,
    /// Publisher.
    pub publisher: Option<String>,
    /// Website.
    pub homepage: Option<String>,
    /// Account management.
    pub account_url: Option<String>,
}

/// Default base address `{pub}`.
pub const DEFAULT_PUB: &str = "/fsip/pub";
/// Default base address `{me}`.
pub const DEFAULT_ME: &str = "/fsip/me";
/// Default base address `{chunks}`.
pub const DEFAULT_CHUNKS: &str = "/fsip/chunks";
/// Default base address `{realms}`.
pub const DEFAULT_REALMS: &str = "/fsip/realms";
/// Default base address `{device}`.
pub const DEFAULT_DEVICE: &str = "/fsip/device";

/// Base URLs (spec §3). Relative values are relative to the origin of the manifest.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoints {
    /// Public, cacheable.
    #[serde(rename = "pub")]
    pub public: Option<String>,
    /// Personal, with sign-in.
    pub me: Option<String>,
    /// Chunks, one URL or several mirrors (spec §7).
    pub chunks: Option<OneOrMany<String>>,
    /// Members area (`realms@1`).
    pub realms: Option<String>,
    /// Per-device entitlements (`device@1`).
    pub device: Option<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            public: Some(DEFAULT_PUB.into()),
            me: Some(DEFAULT_ME.into()),
            chunks: Some(OneOrMany::One(DEFAULT_CHUNKS.into())),
            realms: None,
            device: None,
        }
    }
}

impl Endpoints {
    /// `{pub}` with default.
    pub fn public_base(&self) -> &str {
        self.public.as_deref().unwrap_or(DEFAULT_PUB)
    }

    /// `{me}` with default.
    pub fn me_base(&self) -> &str {
        self.me.as_deref().unwrap_or(DEFAULT_ME)
    }

    /// `{realms}` with default.
    pub fn realms_base(&self) -> &str {
        self.realms.as_deref().unwrap_or(DEFAULT_REALMS)
    }

    /// `{device}` with default.
    pub fn device_base(&self) -> &str {
        self.device.as_deref().unwrap_or(DEFAULT_DEVICE)
    }

    /// All `{chunks}` URLs in order, with default.
    pub fn chunk_bases(&self) -> Vec<String> {
        match &self.chunks {
            Some(c) => c.as_slice().to_vec(),
            None => vec![DEFAULT_CHUNKS.to_owned()],
        }
    }
}

/// Sign-in (spec §4, §5).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    /// Authorization Server.
    pub issuer: String,
    /// Methods.
    pub methods: Vec<AuthMethod>,
    /// What sign-in is required for.
    pub required_for: Option<AuthRequiredFor>,
    /// Different `client_id` (default `urn:fsip:client`).
    pub client_id: Option<String>,
    /// Value for `resource` (RFC 8707).
    pub resource: Option<String>,
    /// Scope (Standard `openid fsip`).
    pub scope: Option<String>,
    /// Kerberos endpoint.
    pub negotiate_endpoint: Option<String>,
    /// Device binding, only `mtls`.
    pub device_binding: Option<String>,
    /// Registration possible (spec §5): the client offers "Create account" and opens
    /// the sign-in page with `prompt=create` in the system browser.
    pub registration: Option<bool>,
}

impl AuthConfig {
    /// Does the server offer registration (missing = no)?
    pub fn offers_registration(&self) -> bool {
        self.registration.unwrap_or(false)
    }
}

/// OIDC parameter for "Create account" (spec §5).
pub const PROMPT_CREATE: &str = "create";

/// Fixed `client_id` of all FSIP clients (spec §5).
pub const DEFAULT_CLIENT_ID: &str = "urn:fsip:client";
/// Standard-Scope (A5).
pub const DEFAULT_SCOPE: &str = "openid fsip";

/// Telemetry details (spec §9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Telemetry {
    /// URL.
    pub url: String,
    /// Collected data (`metrics`, `crashes`, `x-…`).
    pub data: Vec<String>,
    /// Purpose.
    pub purpose: LocalizedText,
}

/// Limits for `cloud_saves@1` (spec §11).
#[skip_serializing_none]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CloudSavesLimits {
    /// Maximum size of a slot.
    pub max_slot_size: Option<u64>,
    /// Maximum number of slots.
    pub max_slots: Option<u32>,
}

/// `legal` block (spec §10, SHOULD fields only; extended in change 2027-01-I).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Legal {
    /// Declared country profiles (MAY): countries the operator targets
    /// with the offer. Only then does the client apply blocks and mandatory flows.
    pub profiles: Option<Vec<DeclaredProfile>>,
    /// Operator.
    pub operator: Option<Operator>,
    /// Country of establishment.
    pub country: Option<String>,
    /// EU representative (replaced by `representatives`, stays readable).
    pub eu_representative: Option<Seller>,
    /// Representatives per legal ground (`dsa`, `gdpr`, `uk_gdpr`, `x-…`).
    pub representatives: Option<Vec<Representative>>,
    /// Points of contact.
    pub contact_points: Option<Vec<ContactPoint>>,
    /// Terms and conditions.
    pub terms_url: Option<String>,
    /// Privacy.
    pub privacy_url: Option<String>,
    /// Access, rectification, erasure.
    pub privacy_requests_url: Option<String>,
    /// Opt-out link and honoring of `Sec-GPC`.
    pub privacy_choices: Option<PrivacyChoices>,
    /// Countries in which personal data is stored.
    pub data_locations: Option<Vec<String>>,
    /// Accessibility statement (EAA).
    pub accessibility_statement_url: Option<String>,
    /// Japan: "特定商取引法に基づく表記".
    pub commerce_disclosure_url: Option<String>,
    /// Refund rules.
    pub refund_policy_url: Option<String>,
    /// Withdrawal on the web (fallback).
    pub withdrawal_url: Option<String>,
    /// Cancellation on the web (fallback, reachable without sign-in).
    pub cancel_url: Option<String>,
    /// Person responsible for editorial content (DE § 18(2) MStV).
    pub editorial_responsible: Option<Contact>,
    /// Directeur de la publication (FR).
    pub publication_director: Option<String>,
    /// Host (FR LCEN).
    pub hosting_provider: Option<Contact>,
    /// Youth protection officer.
    pub youth_protection_officer: Option<Contact>,
    /// Data protection officer or responsible person.
    pub privacy_officer: Option<Contact>,
    /// Dispute resolution.
    pub dispute_resolution: Option<DisputeResolution>,
    /// Self-classification under the DSA.
    pub dsa: Option<DsaInfo>,
    /// Notes on export control and sanctions.
    pub export: Option<ExportInfo>,
    /// Countries the store never delivers to (takes precedence over `markets`).
    pub markets_exclude: Option<Vec<String>>,
    /// Transparency report.
    pub transparency_report_url: Option<String>,
    /// Security contact.
    pub security_contact: Option<String>,
    /// DMCA agent (free-form).
    pub dmca_agent: Option<serde_json::Value>,
}

impl Legal {
    /// Are the operator's name, address and e-mail present (appendix B4, § 5 DDG)?
    pub fn has_operator_identity(&self) -> bool {
        self.operator
            .as_ref()
            .is_some_and(|o| !o.name.is_empty() && o.address.is_some() && o.email.is_some())
    }

    /// Does the store declare profile `code` (exactly or via the `EU` group)?
    pub fn declares(&self, code: &str) -> bool {
        self.profiles
            .iter()
            .flatten()
            .any(|p| p.code.eq_ignore_ascii_case(code))
    }

    /// Tax IDs of the operator; `vat_id` counts as `eu_vat`.
    pub fn tax_ids(&self) -> Vec<TaxId> {
        let Some(o) = &self.operator else {
            return Vec::new();
        };
        let mut out = o.tax_ids.clone().unwrap_or_default();
        if let Some(v) = &o.vat_id {
            if !out.iter().any(|t| &t.value == v) {
                out.push(TaxId {
                    scheme: "eu_vat".into(),
                    value: v.clone(),
                });
            }
        }
        out
    }
}

/// Declared country profile.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DeclaredProfile {
    /// Country or group (`DE`, `EU`, `US`).
    pub code: String,
    /// Version of the profile that was checked against.
    pub version: Option<String>,
}

/// Operator (spec §10).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Operator {
    /// Name.
    pub name: String,
    /// Legal form.
    pub form: Option<String>,
    /// Share capital.
    pub capital: Option<String>,
    /// Authorized representatives.
    pub legal_representatives: Option<Vec<String>>,
    /// Address.
    pub address: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
    /// Phone.
    pub phone: Option<String>,
    /// Register.
    pub register: Option<String>,
    /// VAT ID (stays readable; counts as `eu_vat`).
    pub vat_id: Option<String>,
    /// Tax IDs by scheme (`eu_vat`, `de_widnr`, `gb_vat`, `jp_invoice` …).
    pub tax_ids: Option<Vec<TaxId>>,
    /// Supervisory authority.
    pub supervisory_authority: Option<String>,
}

/// Tax ID.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TaxId {
    /// Schema (`eu_vat`, `de_widnr`, `gb_vat`, `es_nif`, `it_piva`, `fr_siren`, `ca_gst`,
    /// `ca_qst`, `mx_rfc`, `jp_invoice`, `ru_inn`, `x-…`).
    pub scheme: String,
    /// Value.
    pub value: String,
}

/// Representative per legal ground.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Representative {
    /// Legal ground (`dsa`, `gdpr`, `uk_gdpr`, `x-…`).
    #[serde(rename = "for")]
    pub basis: String,
    /// Name.
    pub name: String,
    /// Address.
    pub address: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
}

/// Person or office with contact details.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Contact {
    /// Name.
    pub name: String,
    /// Address.
    pub address: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
    /// Phone.
    pub phone: Option<String>,
}

/// Privacy choice.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PrivacyChoices {
    /// "Do Not Sell or Share".
    pub do_not_sell_url: Option<String>,
    /// Honors `Sec-GPC: 1`.
    pub honors_gpc: Option<bool>,
}

/// Dispute resolution.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DisputeResolution {
    /// Participation in a procedure.
    pub participates: Option<bool>,
    /// Body.
    pub body: Option<String>,
    /// Mediator (FR).
    pub mediator: Option<String>,
}

/// Self-classification under the DSA.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DsaInfo {
    /// Stores third-party content (hosting service).
    pub hosting: Option<bool>,
    /// Online platform.
    pub platform: Option<bool>,
    /// Size (`micro_small`, `other`).
    pub size: Option<String>,
}

/// Note on export control and sanctions.
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExportInfo {
    /// Text the client shows on the legal page.
    pub notice: Option<LocalizedText>,
    /// Sanctions policy.
    pub sanctions_policy_url: Option<String>,
}

/// Point of contact (spec §10).
#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContactPoint {
    /// Audience, e.g. `authorities`, `users`.
    #[serde(rename = "for")]
    pub audience: Option<String>,
    /// E-Mail.
    pub email: Option<String>,
    /// Address (URL).
    pub url: Option<String>,
    /// Phone.
    pub phone: Option<String>,
    /// Languages.
    pub languages: Option<Vec<String>>,
}
