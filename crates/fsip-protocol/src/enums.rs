//! All enumerations of the spec as tolerant types (see [`crate::open_enum!`]).

use crate::open_enum;

open_enum! {
    /// Item kind (`kind`, spec §6).
    pub enum ContentKind {
        /// Application.
        App => "app",
        /// Package.
        Package => "package",
        /// Document.
        Document => "document",
        /// Collection.
        Collection => "collection",
        /// Feed (z. B. News).
        Feed => "feed",
        /// Media.
        Media => "media",
        /// Course.
        Course => "course",
        /// Link.
        Link => "link",
        /// Directory of further servers.
        ServerDirectory => "server-directory",
    }
}

open_enum! {
    /// Access of an entry (`access`, spec §6).
    pub enum ItemAccess {
        /// Free.
        Free => "free",
        /// Sign-in required.
        Login => "login",
        /// Entitlement required.
        Entitlement => "entitlement",
        /// Purchase required.
        Purchase => "purchase",
    }
}

open_enum! {
    /// Access to the server (`access` in the server manifest, spec §4).
    pub enum ServerAccess {
        /// Public.
        Public => "public",
        /// Public with sign-in.
        PublicLogin => "public_login",
        /// Invitation only.
        Invite => "invite",
        /// Organization and external partners.
        OrgExternal => "org_external",
        /// Organization only.
        OrgOnly => "org_only",
    }
}

open_enum! {
    /// Sign-in method (spec §5).
    pub enum AuthMethod {
        /// No sign-in.
        None => "none",
        /// OpenID Connect in the system browser.
        Oidc => "oidc",
        /// Operating system sign-in.
        OsSso => "os_sso",
        /// Client certificate.
        Mtls => "mtls",
        /// Device Code.
        DeviceCode => "device_code",
        /// Fixed API key.
        ApiKey => "api_key",
    }
}

open_enum! {
    /// `auth.required_for` (A4).
    pub enum AuthRequiredFor {
        /// Never.
        None => "none",
        /// Individual items.
        Some => "some",
        /// Everything.
        All => "all",
    }
}

open_enum! {
    /// Operating system of a target (spec §7).
    pub enum Os {
        /// Windows.
        Windows => "windows",
        /// macOS.
        Macos => "macos",
        /// Linux.
        Linux => "linux",
        /// Android.
        Android => "android",
        /// iOS.
        Ios => "ios",
        /// FreeBSD (spec §7; not in the schema).
        Freebsd => "freebsd",
        /// Any.
        Any => "any",
    }
}

open_enum! {
    /// Architecture of a target (spec §7).
    pub enum Arch {
        /// x86-64.
        X64 => "x64",
        /// x86.
        X86 => "x86",
        /// ARM64.
        Arm64 => "arm64",
        /// ARM32 (spec §7; not in the schema).
        Arm32 => "arm32",
        /// RISC-V 64 (spec §7; not in the schema).
        Riscv64 => "riscv64",
        /// Universal-Binary.
        Universal => "universal",
        /// Any.
        Any => "any",
    }
}

open_enum! {
    /// Status in the timestamp (spec §4).
    pub enum ServerStatus {
        /// Normal.
        Ok => "ok",
        /// Degraded.
        Degraded => "degraded",
        /// Maintenance.
        Maintenance => "maintenance",
    }
}

open_enum! {
    /// State of a service (`health`, spec §9).
    pub enum HealthState {
        /// Normal.
        Ok => "ok",
        /// Degraded.
        Degraded => "degraded",
        /// Down.
        Down => "down",
    }
}

open_enum! {
    /// Kind of update rule (spec §7).
    pub enum UpdatePolicyType {
        /// Optional.
        Optional => "optional",
        /// Recommended.
        Recommended => "recommended",
        /// Mandatory.
        Required => "required",
        /// Mandatory from `deadline`.
        RequiredBy => "required_by",
        /// Security update (mandatory).
        Security => "security",
    }
}

open_enum! {
    /// Encoding of a chunk (spec §7).
    pub enum ChunkEncoding {
        /// Unchanged.
        Identity => "identity",
        /// zstd-compressed.
        Zstd => "zstd",
        /// zstd, then AES-256-GCM.
        ZstdAes256Gcm => "zstd+aes256gcm",
    }
}

open_enum! {
    /// Base folder for save games (spec §7).
    pub enum SaveBase {
        /// User data.
        UserData => "user_data",
        /// User configuration.
        UserConfig => "user_config",
        /// Documents.
        UserDocuments => "user_documents",
    }
}

open_enum! {
    /// Right from an entitlement (spec §8). The former value `run` no longer exists:
    /// it is read as `Unknown("run")` and ignored (FSIP has no right to launch).
    pub enum Grant {
        /// View.
        View => "view",
        /// Download.
        Download => "download",
        /// Stream.
        Stream => "stream",
    }
}

open_enum! {
    /// Origin of an entitlement (spec §8).
    pub enum EntitlementSource {
        /// Free.
        Free => "free",
        /// Purchase.
        Purchase => "purchase",
        /// Subscription.
        Subscription => "subscription",
        /// Role in the organization.
        OrgRole => "org_role",
        /// Course.
        Course => "course",
        /// Trial version.
        Trial => "trial",
        /// Gift.
        Gift => "gift",
        /// Redeemed.
        Redeem => "redeem",
        /// Family.
        Family => "family",
    }
}

open_enum! {
    /// Behavior on revocation (spec §8 "End of an entitlement"). The client treats the former
    /// value `lock` and unknown values like `keep` ([`OnRevoke::effective`]).
    pub enum OnRevoke {
        /// Keep (default): stays installed and launchable.
        Keep => "keep",
        /// Request removal: notice and an uninstall button; automatic only with
        /// a policy and only for managed servers.
        Remove => "remove",
    }
}

impl OnRevoke {
    /// Effective value: `remove` stays `remove`, everything else (including `lock`) is `keep`.
    pub fn effective(v: Option<&Self>) -> Self {
        match v {
            Some(Self::Remove) => Self::Remove,
            _ => Self::Keep,
        }
    }
}

open_enum! {
    /// State of an entitlement (spec §8): if the field is missing, `active` applies.
    pub enum EntitlementState {
        /// The right exists.
        Active => "active",
        /// The right has ended; `ended_reason` and `ended_at` are required.
        Ended => "ended",
    }
}

open_enum! {
    /// Reason for the end of a right (spec §8). Further values with `x-`.
    pub enum EndedReason {
        /// Subscription ended.
        SubscriptionEnded => "subscription_ended",
        /// Refunded (refund, withdrawal).
        Refunded => "refunded",
        /// Payment charged back.
        Chargeback => "chargeback",
        /// Role or group lost.
        RoleRemoved => "role_removed",
        /// Course over.
        CourseEnded => "course_ended",
        /// Trial period over.
        TrialEnded => "trial_ended",
        /// License expired.
        Expired => "expired",
        /// Revoked by the operator.
        Revoked => "revoked",
        /// Transferred from the device to an account (`device@1`); no "access ended" notice.
        Transferred => "transferred",
    }
}

open_enum! {
    /// Sort order (spec §6).
    pub enum SortKey {
        /// Title (ascending).
        Title => "title",
        /// Updated (descending).
        Updated => "updated",
        /// Published (descending).
        Released => "released",
        /// Price (descending).
        Price => "price",
        /// Popularity (descending).
        Popularity => "popularity",
    }
}

open_enum! {
    /// Load mode of the catalog (spec §6).
    pub enum CatalogMode {
        /// Load all parts.
        Full => "full",
        /// Load only the needed parts.
        Lazy => "lazy",
    }
}

open_enum! {
    /// Price type (spec §8).
    pub enum PriceType {
        /// Gross.
        Gross => "gross",
        /// Net.
        Net => "net",
    }
}

open_enum! {
    /// Role of a seller (spec §8).
    pub enum SellerRole {
        /// Merchant.
        Merchant => "merchant",
        /// Reseller of Record.
        ResellerOfRecord => "reseller_of_record",
    }
}

open_enum! {
    /// Order status (spec §8).
    pub enum OrderStatus {
        /// Created.
        Created => "created",
        /// Waiting for payment.
        PendingPayment => "pending_payment",
        /// Processing.
        Processing => "processing",
        /// Paid.
        Paid => "paid",
        /// Delivered.
        Fulfilled => "fulfilled",
        /// Failed.
        Failed => "failed",
        /// Expired.
        Expired => "expired",
        /// Cancelled.
        Canceled => "canceled",
        /// Refunded.
        Refunded => "refunded",
        /// Disputed.
        Disputed => "disputed",
        /// Waiting for approval.
        PendingApproval => "pending_approval",
    }
}

open_enum! {
    /// Payment method (spec §8).
    pub enum PaymentOptionType {
        /// Payment page.
        HostedUrl => "hosted_url",
        /// Invoice.
        Invoice => "invoice",
        /// Free.
        Free => "free",
    }
}

open_enum! {
    /// Text of the order button (spec §8).
    pub enum ConfirmLabel {
        /// "Order with obligation to pay" (German: "Zahlungspflichtig bestellen").
        OrderWithObligationToPay => "order_with_obligation_to_pay",
        /// "Subscribe with obligation to pay" (German: "Kostenpflichtig abonnieren").
        SubscribeWithObligationToPay => "subscribe_with_obligation_to_pay",
        /// "Get for free" (German: "Kostenlos erhalten").
        GetFree => "get_free",
        /// "Send for approval" (German: "Zur Freigabe senden").
        RequestApproval => "request_approval",
    }
}

open_enum! {
    /// Next step after confirming (spec §8).
    pub enum ConfirmAction {
        /// Open the payment page in the system browser.
        HostedUrl => "hosted_url",
        /// Nothing more.
        None => "none",
        /// Waiting for approval.
        PendingApproval => "pending_approval",
    }
}

open_enum! {
    /// Error code (`fsip_code`, spec §9).
    pub enum FsipCode {
        /// No common version.
        VersionUnsupported => "version_unsupported",
        /// Malformed request.
        InvalidRequest => "invalid_request",
        /// Sign-in required.
        AuthRequired => "auth_required",
        /// Stronger sign-in required.
        InsufficientUserAuthentication => "insufficient_user_authentication",
        /// No permission.
        Forbidden => "forbidden",
        /// Entitlement expired.
        EntitlementExpired => "entitlement_expired",
        /// Right ended (spec §8 "End of an entitlement").
        EntitlementRevoked => "entitlement_revoked",
        /// The account has no right to an item with a public teaser.
        NotGranted => "not_granted",
        /// Region blocked.
        RegionBlocked => "region_blocked",
        /// Unknown.
        NotFound => "not_found",
        /// Already purchased.
        AlreadyOwned => "already_owned",
        /// Price changed.
        PriceChanged => "price_changed",
        /// Save game conflict.
        SaveConflict => "save_conflict",
        /// If-Match missing.
        PreconditionRequired => "precondition_required",
        /// Order expired.
        OrderExpired => "order_expired",
        /// Payment failed.
        PaymentFailed => "payment_failed",
        /// Too many requests.
        RateLimited => "rate_limited",
        /// Maintenance.
        Maintenance => "maintenance",
        /// The code requires a passphrase (spec §8 "Redeeming").
        PassphraseRequired => "passphrase_required",
        /// Wrong passphrase; the body never says how many attempts are left.
        PassphraseInvalid => "passphrase_invalid",
        /// All redemptions of a code are used up.
        CodeExhausted => "code_exhausted",
        /// Code expired, not yet valid or withdrawn.
        CodeExpired => "code_expired",
        /// Code only valid with an account or only per device.
        HolderNotAllowed => "holder_not_allowed",
    }
}

impl FsipCode {
    /// HTTP status per the table in spec §9 (`None` for unknown codes).
    pub fn http_status(&self) -> Option<u16> {
        Some(match self {
            Self::VersionUnsupported | Self::InvalidRequest => 400,
            Self::AuthRequired | Self::InsufficientUserAuthentication => 401,
            Self::PaymentFailed => 402,
            Self::Forbidden
            | Self::EntitlementExpired
            | Self::EntitlementRevoked
            | Self::NotGranted
            | Self::RegionBlocked
            | Self::PassphraseRequired
            | Self::PassphraseInvalid
            | Self::HolderNotAllowed => 403,
            Self::NotFound => 404,
            Self::AlreadyOwned | Self::PriceChanged | Self::SaveConflict => 409,
            Self::OrderExpired | Self::CodeExhausted | Self::CodeExpired => 410,
            Self::PreconditionRequired => 428,
            Self::RateLimited => 429,
            Self::Maintenance => 503,
            Self::Unknown(_) => return None,
        })
    }
}

open_enum! {
    /// Suggested user action (spec §9).
    pub enum UserAction {
        /// Sign in.
        Login => "login",
        /// Sign in with a stronger method.
        StepUp => "step_up",
        /// Renew.
        Renew => "renew",
        /// Buy.
        Purchase => "purchase",
        /// Update the client.
        UpdateClient => "update_client",
        /// Retry.
        Retry => "retry",
        /// Contact support.
        ContactSupport => "contact_support",
    }
}

open_enum! {
    /// Name of a live notice (spec §9).
    pub enum EventName {
        /// Catalog or releases changed.
        SnapshotChanged => "snapshot.changed",
        /// Entitlements changed.
        EntitlementsChanged => "entitlements.changed",
        /// Order status changed.
        OrderChanged => "order.changed",
        /// Session ended.
        SessionRevoked => "session.revoked",
        /// Maintenance or outage.
        StatusChanged => "status.changed",
    }
}

open_enum! {
    /// Reason for a report (spec §10).
    pub enum ReportReason {
        /// Copyright.
        Copyright => "copyright",
        /// Trademark.
        Trademark => "trademark",
        /// Illegal.
        Illegal => "illegal",
        /// Malware.
        Malware => "malware",
        /// Youth protection.
        Minors => "minors",
        /// Privacy.
        Privacy => "privacy",
        /// Harassment (posts, spec §16).
        Harassment => "harassment",
        /// Hate speech.
        Hate => "hate",
        /// Spam.
        Spam => "spam",
        /// Fraud.
        Scam => "scam",
        /// Sexual content.
        SexualContent => "sexual_content",
        /// Violence.
        Violence => "violence",
        /// Self-harm.
        SelfHarm => "self_harm",
        /// Other.
        Other => "other",
    }
}

open_enum! {
    /// State of a report (schema assumption).
    pub enum ReportStatus {
        /// Received.
        Received => "received",
        /// Under review.
        InReview => "in_review",
        /// Action taken.
        ActionTaken => "action_taken",
        /// No action (spec §10, change 2027-01-J).
        NoAction => "no_action",
        /// Rejected.
        Rejected => "rejected",
        /// Closed.
        Closed => "closed",
    }
}

open_enum! {
    /// Kind of age rating (spec §10).
    pub enum AgeRatingType {
        /// Ab X.
        MinAge => "min_age",
        /// From–to.
        Range => "range",
        /// Parental guidance recommended.
        Guidance => "guidance",
        /// Adults only.
        AdultOnly => "adult_only",
        /// Banned.
        Refused => "refused",
        /// Rating pending.
        Pending => "pending",
        /// Not rated.
        Unrated => "unrated",
        /// Exempt.
        Exempt => "exempt",
    }
}

open_enum! {
    /// Bindingness of an age rating (spec §10).
    pub enum RatingBinding {
        /// Legal limit.
        Legal => "legal",
        /// Recommendation.
        Advisory => "advisory",
    }
}

open_enum! {
    /// Origin of an age rating (spec §10).
    pub enum RatingSourceMethod {
        /// Authority.
        Authority => "authority",
        /// IARC.
        Iarc => "iarc",
        /// Self-assessment.
        SelfRated => "self",
        /// The store's questionnaire.
        StoreSurvey => "store_survey",
    }
}

open_enum! {
    /// Profile name (spec §2).
    pub enum ProfileName {
        /// Required profile.
        Core => "core",
        /// Sign-in.
        Auth => "auth",
        /// Entitlements.
        Entitlements => "entitlements",
        /// Orders.
        Commerce => "commerce",
        /// Redeeming.
        Redeem => "redeem",
        /// Personal lists.
        Feeds => "feeds",
        /// Server-side search.
        Search => "search",
        /// Changes.
        Changes => "changes",
        /// Live notices.
        Live => "live",
        /// Health.
        Health => "health",
        /// Reports.
        Reports => "reports",
        /// Save games.
        CloudSaves => "cloud_saves",
        /// Telemetry.
        Telemetry => "telemetry",
    }
}

open_enum! {
    /// Block type of a description (spec §6).
    pub enum DescriptionBlockType {
        /// Heading.
        Heading => "heading",
        /// Paragraph.
        Paragraph => "paragraph",
        /// List.
        List => "list",
        /// Image.
        Image => "image",
        /// Video.
        Video => "video",
        /// Table.
        Table => "table",
        /// Code.
        Code => "code",
        /// Callout.
        Notice => "notice",
        /// Link.
        Link => "link",
    }
}

open_enum! {
    /// Media kind (spec §6).
    pub enum MediaType {
        /// Image.
        Image => "image",
        /// Video.
        Video => "video",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_values_survive() {
        let k: ContentKind = serde_json::from_str("\"x-company-game\"").unwrap();
        assert!(!k.is_known());
        assert!(k.is_extension());
        assert_eq!(serde_json::to_string(&k).unwrap(), "\"x-company-game\"");
        let k: ContentKind = serde_json::from_str("\"server-directory\"").unwrap();
        assert_eq!(k, ContentKind::ServerDirectory);
        assert_eq!(FsipCode::SaveConflict.http_status(), Some(409));
    }
}
