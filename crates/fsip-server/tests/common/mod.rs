//! Test environment: signed example server (testkit), static directory,
//! test issuer, running fsip-server on a free port.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    missing_docs
)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use fsip_protocol::{Grant, ItemId, Offer, PayloadKind, Price, PriceType, Seller, SellerRole};
use fsip_server::auth::StaticJwks;
use fsip_server::conformance::ConformanceConfig;
use fsip_server::jose::{JwkSet, JwsSigner};
use fsip_server::statics::StaticConfig;
use fsip_server::store::{OfferRecord, Sealed, StoredKey, Stores};
use fsip_server::{AuthSetup, FsipServer, ServerBuilder, Settings};
use fsip_trust::testkit::TestServer;

pub const ISSUER: &str = "https://login.test.example";
pub const PROTECTED: &str = "de.indie.game";
pub const FREE_ITEM: &str = "de.demo.free";
pub const WEBHOOK_SECRET: &[u8] = b"webhook-secret";
pub const ISSUER_SEED: [u8; 32] = [42; 32];

pub fn issuer_key() -> JwsSigner {
    JwsSigner::ed25519_from_seed(&ISSUER_SEED)
        .unwrap()
        .with_kid("test")
}

pub struct Harness {
    /// Public address (`public_url`).
    pub base: String,
    /// Actual address of this instance.
    pub local: String,
    pub server: FsipServer,
    pub kit: TestServer,
    pub stores: Stores,
    _dir: tempfile::TempDir,
}

fn offer(id: &str, item: &str, amount: &str) -> OfferRecord {
    OfferRecord {
        offer: Offer {
            id: id.into(),
            item: Some(ItemId::new(item)),
            name: Some("Testangebot".into()),
            price: Price {
                amount: amount.into(),
                currency: "EUR".into(),
                price_type: PriceType::Gross,
                previous_lowest: None,
                personalised: None,
            },
            tax_note: None,
            seller: Seller {
                name: "Indie Studio UG".into(),
                address: Some("Weg 2, 54321 Stadt, DE".into()),
                email: Some("shop@indie.de".into()),
                role: Some(SellerRole::Merchant),
                ..Seller::default()
            },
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
        grants: vec![Grant::Download],
        item_kind: Some("app".into()),
        edition: None,
        bundle: Vec::new(),
    }
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn publish_dir(kit: &TestServer, root: &Path) {
    let manifest = serde_json::json!({
        "fsip": ["2027-01"], "version": 1,
        "server": {"name": {"de": "Testserver"}},
        "id": kit.server_id,
        "profiles": {"core": 1, "auth": 1, "entitlements": 1, "commerce": 1, "redeem": 1,
                     "live": 1, "health": 1, "reports": 1},
        "requires": ["core@1"],
        "endpoints": {"pub": "/fsip/pub", "me": "/fsip/me", "chunks": "/fsip/chunks"},
        "auth": {"issuer": ISSUER, "methods": ["oidc"], "required_for": "some"},
        "access": "public",
    });
    write(
        root,
        ".well-known/fsip.json",
        &kit.target(PayloadKind::Server, &manifest).file,
    );
    write(root, "fsip/pub/root/1.json", &kit.root1.file);
    write(root, "fsip/chunks/abcd", b"verschluesselt");
    write(root, "fsip/pub/evil.html", b"<script>alert(1)</script>");
}

pub fn seed(stores: &Stores) {
    stores
        .offers
        .put(offer("game-std", PROTECTED, "19.99"))
        .unwrap();
    stores
        .offers
        .put(offer("demo-free", FREE_ITEM, "0.00"))
        .unwrap();
    // Net offer (USA) and subscription (change 2027-01-I).
    let mut us = offer("tool-us", "de.indie.tool", "10.00");
    us.offer.price.price_type = PriceType::Net;
    us.offer.price.currency = "USD".into();
    us.tax_rate = "7.25".into();
    stores.offers.put(us).unwrap();
    let mut sub = offer("plus-monthly", "de.indie.plus", "4.99");
    sub.offer.subscription = Some(fsip_protocol::orders::Subscription {
        period: "P1M".into(),
        renewal: Some("auto".into()),
        ..Default::default()
    });
    stores.offers.put(sub).unwrap();
    // Bundle (collection): game and soundtrack together.
    let mut deluxe = offer("deluxe", "de.indie.deluxe", "24.99");
    deluxe.bundle = vec![ItemId::new(PROTECTED), ItemId::new("de.indie.ost")];
    stores.offers.put(deluxe).unwrap();
    stores
        .keys
        .put(
            &ItemId::new(PROTECTED),
            StoredKey {
                key_id: "k1".into(),
                release_at: None,
                key: Sealed::new([7; 32]),
            },
        )
        .unwrap();
    stores
        .keys
        .put(
            &ItemId::new(PROTECTED),
            StoredKey {
                key_id: "k2".into(),
                release_at: Some(fsip_protocol::UtcTime::now_system().plus_seconds(86_400)),
                key: Sealed::new([8; 32]),
            },
        )
        .unwrap();
    for code in ["CODE-1", "CODE-2"] {
        code_batch(stores, &format!("rb_seed_{code}"), &[code], |_| {});
    }
}

/// Creates a batch with the codes (the server stores only hashes).
pub fn code_batch(
    stores: &Stores,
    id: &str,
    codes: &[&str],
    f: impl FnOnce(&mut fsip_server::store::CodeBatch),
) {
    let mut b: fsip_server::store::CodeBatch = serde_json::from_value(serde_json::json!({
        "id": id, "label": "Test", "created_at": "2026-12-14T00:00:00Z",
        "items": [{"item": PROTECTED, "grant": ["download"]}],
        "count": codes.len(), "max_redemptions": 1, "holders": ["account"],
        "transferable": true
    }))
    .unwrap();
    f(&mut b);
    let hashes: Vec<String> = codes
        .iter()
        .map(|c| fsip_server::store::code_hash(&fsip_admin::pairing::normalize(c)))
        .collect();
    stores.redeem.add_batch(&b, &hashes).unwrap();
}

pub async fn start(stores: Stores) -> Harness {
    start_at(stores, None).await
}

/// Like [`start`], but with a fixed public URL (several instances behind
/// a load balancer share `public_url`).
pub async fn start_at(stores: Stores, public_url: Option<&str>) -> Harness {
    start_with(stores, public_url, None).await
}

/// Like [`start_at`], with a bridge for live notices to other instances.
pub async fn start_with(
    stores: Stores,
    public_url: Option<&str>,
    bridge: Option<Arc<dyn fsip_server::events::EventBridge>>,
) -> Harness {
    start_full(stores, public_url, bridge, None).await
}

/// Like [`start_with`], with custom limits of the limiter.
pub async fn start_full(
    stores: Stores,
    public_url: Option<&str>,
    bridge: Option<Arc<dyn fsip_server::events::EventBridge>>,
    limits: Option<fsip_server::ratelimit::Limits>,
) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    let dir = tempfile::tempdir().unwrap();
    let kit = TestServer::new();
    publish_dir(&kit, dir.path());
    seed(&stores);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let local = format!("http://{addr}");
    let base = public_url.map_or(local.clone(), str::to_owned);
    let mut settings = Settings::new(&base);
    settings.sse_heartbeat_secs = 1;
    let entitlements_key =
        fsip_trust::KeyPair::from_secret_bytes(&kit.keys.entitlements.secret_bytes());
    let mut builder = ServerBuilder::new(
        settings,
        kit.server_id,
        entitlements_key,
        AuthSetup::jwks(
            ISSUER,
            vec![base.clone()],
            Arc::new(StaticJwks(JwkSet {
                keys: vec![issuer_key().public_jwk().clone()],
            })),
        ),
    )
    .development_mode()
    .stores(stores.clone())
    .fake_payments(WEBHOOK_SECRET.to_vec())
    .statics(StaticConfig {
        root: dir.path().to_owned(),
        chunks_path: "/fsip/chunks".into(),
        require_chunk_grant: true,
    });
    if let Some(br) = bridge {
        builder = builder.event_bridge(br);
    }
    if let Some(l) = limits {
        builder = builder.limits(l);
    }
    let server = builder.build().unwrap();
    let app = server
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Harness {
        base,
        local,
        server,
        kit,
        stores,
        _dir: dir,
    }
}

impl Harness {
    #[allow(dead_code)]
    pub fn dir(&self) -> &Path {
        self._dir.path()
    }

    pub fn conformance(&self) -> ConformanceConfig {
        ConformanceConfig {
            base_url: self.base.clone(),
            issuer: ISSUER.into(),
            audience: self.base.clone(),
            issuer_key: issuer_key(),
            pub_path: "/fsip/pub".into(),
            me_path: "/fsip/me".into(),
            protected_item: PROTECTED.into(),
            paid_offer: Some("game-std".into()),
            free_offer: Some("demo-free".into()),
            webhook_path: Some("/webhooks/payment".into()),
            sse_timeout_secs: Some(5),
        }
    }

    pub fn client(&self) -> fsip_server::conformance::client::Client {
        fsip_server::conformance::client::Client::new(self.conformance()).unwrap()
    }
}
