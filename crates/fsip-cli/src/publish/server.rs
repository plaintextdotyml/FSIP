//! Server manifest `/.well-known/fsip.json` (spec §4) from the configuration and `legal.json`.

use std::collections::{BTreeMap, BTreeSet};

use fsip_protocol::markets::MarketsBlock;
use fsip_protocol::server_manifest::{Legal, ServerInfo};
use fsip_protocol::version::SPEC_VERSION;
use fsip_protocol::{
    ContentKind, Endpoints, Item, OneOrMany, ServerAccess, ServerId, ServerManifest,
};

use crate::error::Result;
use crate::fsutil;
use crate::project::Project;

/// Builds the server manifest (the version is set when signing).
pub fn build(p: &Project, id: ServerId, items: &[Item]) -> Result<(ServerManifest, Vec<String>)> {
    let legal: Option<Legal> = fsutil::read_json_opt(&p.legal_path())?;
    let markets: Option<MarketsBlock> = fsutil::read_json_opt(&p.markets_path())?;
    let feedback = crate::feedback::load(p)?;
    build_with_legal(p, id, items, legal, markets, feedback)
}

/// Like [`build`], with a given `legal` block (selective publishing: the
/// last published state instead of `legal.json`).
pub fn build_with_legal(
    p: &Project,
    id: ServerId,
    items: &[Item],
    legal: Option<Legal>,
    markets: Option<MarketsBlock>,
    feedback: Option<fsip_protocol::feedback::FeedbackManifest>,
) -> Result<(ServerManifest, Vec<String>)> {
    let cfg = &p.config;
    let mut warnings = Vec::new();
    if let Some(m) = &markets {
        let problems = fsip_protocol::markets::validate_rules(m);
        if !problems.is_empty() {
            return Err(crate::error::CliError::Consistency(
                problems
                    .into_iter()
                    .map(|x| format!("markets.json: {x}"))
                    .collect(),
            ));
        }
    }
    if !legal.as_ref().is_some_and(Legal::has_operator_identity) {
        warnings.push(
            "legal.json: the operator's name, address and e-mail are missing (spec §10, required in DE per § 5 DDG)"
                .to_owned(),
        );
    }
    let kinds: BTreeSet<String> = items.iter().map(|i| i.entry.kind.to_string()).collect();
    let chunks = if cfg.endpoints.chunks.len() == 1 {
        OneOrMany::One(cfg.endpoints.chunks[0].clone())
    } else {
        OneOrMany::Many(cfg.endpoints.chunks.clone())
    };
    let dynamic = cfg.dynamic.as_ref();
    let mut profiles = BTreeMap::from([("core".to_owned(), 1)]);
    if let Some(d) = dynamic {
        profiles.extend(d.profiles.iter().map(|(k, v)| (k.clone(), *v)));
    }
    // Ratings (`feedback@1`, `feedback.json`, Studio "Community"): only with a server.
    if let Some(f) = &feedback {
        f.validate().map_err(|e| {
            crate::error::CliError::Consistency(vec![format!("feedback.json: {e}")])
        })?;
        if f.rating.is_some() {
            if dynamic.is_none() {
                return Err(crate::error::CliError::Consistency(vec![
                    "feedback.json: ratings need a server ([dynamic] with fsip-serverd)".into(),
                ]));
            }
            profiles.insert("feedback".into(), 1);
        }
    }
    let m = ServerManifest {
        fsip: vec![SPEC_VERSION.into()],
        version: 0,
        expires: None,
        server: ServerInfo {
            name: cfg.server.name.clone(),
            icon: None,
            publisher: cfg.server.publisher.clone(),
            homepage: cfg.server.homepage.clone(),
            account_url: dynamic.and_then(|d| d.account_url.clone()),
        },
        id,
        profiles,
        requires: vec!["core@1".into()],
        endpoints: Some(Endpoints {
            public: Some(cfg.endpoints.public.clone()),
            me: dynamic.map(|d| d.me.clone()),
            chunks: Some(chunks),
            realms: None,
            device: None,
        }),
        auth: dynamic.and_then(|d| d.auth.clone()),
        access: Some(ServerAccess::parse(&cfg.server.access)),
        content_kinds: Some(kinds.iter().map(|k| ContentKind::parse(k)).collect()),
        legal,
        telemetry: None,
        cloud_saves: None,
        moved_to: None,
        attestations: None,
        delivery: cfg.delivery.map(|d| fsip_protocol::Delivery {
            max_parallel: d.max_parallel,
            range: d.range,
        }),
        markets,
        feedback: feedback.filter(|f| f.rating.is_some()),
        catalog_access: None,
        realms: None,
    };
    Ok((m, warnings))
}
