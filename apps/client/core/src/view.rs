//! Store pages from catalog and layout (spec §6): blocks, sources, `repeat`, `strings`.

use std::collections::BTreeMap;

use fsip_protocol::catalog::{FacetValue, PriceHint};
use fsip_protocol::layout::{ContentBlock, Layout, LayoutBlock, LayoutSource, Query};
use fsip_protocol::{
    CatalogPart, ContentKind, EntrySummary, Filter, FilterTerm, KnownLayoutBlock, OpenTagged,
    ServerId, SortKey,
};

use crate::connection::Freshness;
use crate::core::ClientCore;
use crate::dto::{
    AccentView, BlockView, Card, DataSource, ServerSummary, StoreView, TabView, Tile,
};
use crate::error::{ClientError, Result};
use crate::library::LibraryRecord;
use crate::net::Transport;
use crate::servers::ServerRecord;
use crate::text::Localizer;
/// Default count per source.
pub const DEFAULT_LIMIT: u32 = 12;
/// Maximum count per source.
pub const MAX_LIMIT: u32 = 100;

fn facet_values(v: &FacetValue) -> Vec<String> {
    let s = |x: &serde_json::Value| match x {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match v {
        FacetValue::One(x) => vec![s(x)],
        FacetValue::Many(xs) => xs.iter().map(s).collect(),
    }
}

fn term_matches(e: &EntrySummary, t: &FilterTerm, l: &Localizer) -> bool {
    if let Some(k) = &t.kind {
        if e.kind.as_str() != k {
            return false;
        }
    }
    if let Some(c) = &t.category {
        if !e.categories.as_ref().is_some_and(|cs| cs.contains(c)) {
            return false;
        }
    }
    if let Some(tag) = &t.tag {
        let ok = e.tags.as_ref().is_some_and(|tags| {
            tags.iter().any(|x| {
                x.string_key() == Some(tag.trim_start_matches("t:"))
                    || l.text(x).eq_ignore_ascii_case(tag)
                    || matches!(x, fsip_protocol::LocalizedText::Plain(p) if p == tag)
            })
        });
        if !ok {
            return false;
        }
    }
    if let Some(f) = &t.facet {
        for (name, want) in f {
            let has = e
                .facets
                .as_ref()
                .and_then(|m| m.get(name))
                .is_some_and(|v| facet_values(v).iter().any(|x| x == want));
            if !has {
                return false;
            }
        }
    }
    true
}

/// Filter per spec §6: object or list, everything AND.
pub fn matches(e: &EntrySummary, f: &Filter, l: &Localizer) -> bool {
    f.as_slice().iter().all(|t| term_matches(e, t, l))
}

fn price_value(e: &EntrySummary) -> f64 {
    match &e.price_hint {
        Some(PriceHint::Price(p)) => p.amount.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Sorts per spec §6: `title` ascending, all others descending.
pub fn sort_entries(entries: &mut [EntrySummary], sort: Option<&SortKey>, l: &Localizer) {
    match sort {
        Some(SortKey::Title) => entries.sort_by_key(|e| l.text(&e.name).to_lowercase()),
        Some(SortKey::Updated) => entries.sort_by_key(|e| std::cmp::Reverse(e.updated)),
        Some(SortKey::Released) => entries.sort_by_key(|e| std::cmp::Reverse(e.released)),
        Some(SortKey::Price) => entries.sort_by(|a, b| price_value(b).total_cmp(&price_value(a))),
        // `popularity` is known only to the server; without `search` the catalog order stays.
        _ => {}
    }
}

pub(crate) fn price_text(e: &EntrySummary, l: &Localizer) -> Option<String> {
    match &e.price_hint {
        Some(PriceHint::Price(p)) => Some(format!(
            "{} {}{}",
            p.amount,
            p.currency,
            if p.price_type == fsip_protocol::PriceType::Net {
                " net"
            } else {
                ""
            }
        )),
        Some(PriceHint::Text(t)) => Some(l.text(t)),
        None => None,
    }
}

/// Icon for the UI: hash, or empty for the packing tool's placeholder icon
/// (the UI then shows its own monogram tile).
pub fn icon_ref(icon: &fsip_protocol::Sha256Hash) -> String {
    if fsip_protocol::catalog::is_placeholder_icon(icon) {
        String::new()
    } else {
        icon.to_string()
    }
}

/// Content kinds this client can display.
pub fn kind_supported(k: &ContentKind) -> bool {
    k.is_known()
}

/// Cards and visibility for building a store page: in the client from library,
/// markets and platform, simple in Studio's preview.
pub trait CardSource: Sync {
    /// Card of an entry.
    fn card(&self, e: &EntrySummary) -> Card;
    /// Visible (markets, matching only)?
    fn visible(&self, e: &EntrySummary) -> bool;
}

struct ClientCards<'a, T: Transport> {
    core: &'a ClientCore<T>,
    rec: &'a ServerRecord,
    l: &'a Localizer,
    only_mine: bool,
    library: &'a BTreeMap<String, LibraryRecord>,
    country: String,
}

impl<T: Transport> CardSource for ClientCards<'_, T> {
    fn card(&self, e: &EntrySummary) -> Card {
        let lib = self.library.get(e.id.as_str());
        Card {
            score: None,
            server_id: self.rec.server_id.to_string(),
            item_id: e.id.to_string(),
            name: self.l.text(&e.name),
            summary: self.l.text(&e.summary),
            kind: e.kind.to_string(),
            kind_supported: kind_supported(&e.kind),
            game: e.is_game(),
            runs_here: self.core.cfg.host.matches(e.platforms.as_deref()),
            icon: icon_ref(&e.icon),
            access: e.access.to_string(),
            price: price_text(e, self.l),
            installed: lib.is_some(),
            update_available: lib.is_some_and(|r| r.update.is_some()),
            rating: self.core.card_rating(self.rec, e, self.l),
        }
    }

    fn visible(&self, e: &EntrySummary) -> bool {
        // Markets (spec §6, change 2027-01-F): hide outside the user's own country,
        // installed content stays visible.
        // Market rules (change 2027-01-I): hide "not available", "display only"
        // stays visible.
        let market_ok = self.library.contains_key(e.id.as_str())
            || crate::legal::entry_verdict(
                e,
                self.rec.manifest.markets.as_ref(),
                self.rec.manifest.legal.as_ref(),
                &self.country,
            ) != fsip_protocol::markets::MarketVerdict::NotAvailable;
        market_ok && (!self.only_mine || self.core.cfg.host.matches(e.platforms.as_deref()))
    }
}

pub(crate) struct Builder<'a> {
    pub(crate) cards: &'a dyn CardSource,
    pub(crate) entries: &'a [EntrySummary],
    pub(crate) head: Option<&'a CatalogPart>,
    pub(crate) l: &'a Localizer,
    /// Secured time for `visible` (change 2027-01-K1).
    pub(crate) now: i64,
    /// Tabs of the layout (link targets).
    pub(crate) tabs: Vec<(String, String)>,
}

impl Builder<'_> {
    pub(crate) fn card(&self, e: &EntrySummary) -> Card {
        self.cards.card(e)
    }

    pub(crate) fn visible(&self, e: &EntrySummary) -> bool {
        self.cards.visible(e)
    }

    /// In lists, queries and search: visible and not an add-on (spec §6 "Relations"
    /// no. 1: an add-on appears on the base's product page, in lists only if
    /// the source names it explicitly).
    pub(crate) fn listed(&self, e: &EntrySummary) -> bool {
        self.visible(e) && e.base().is_none()
    }

    pub(crate) fn query(&self, q: &Query) -> Vec<Card> {
        let mut list: Vec<EntrySummary> = self
            .entries
            .iter()
            .filter(|e| self.listed(e))
            .filter(|e| q.filter.as_ref().is_none_or(|f| matches(e, f, self.l)))
            .cloned()
            .collect();
        sort_entries(&mut list, q.sort.as_ref(), self.l);
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
        list.iter().take(limit).map(|e| self.card(e)).collect()
    }

    fn facet_tiles(&self, facet: &str) -> Vec<Tile> {
        self.facet_pairs(facet)
            .into_iter()
            .map(|(id, name)| Tile {
                id,
                name,
                filter: format!("facet:{facet}"),
            })
            .collect()
    }

    fn facet_pairs(&self, facet: &str) -> Vec<(String, String)> {
        self.head
            .and_then(|h| h.facets.as_ref())
            .and_then(|fs| fs.iter().find(|f| f.id == facet))
            .map(|f| {
                f.values
                    .iter()
                    .map(|v| {
                        let id = match &v.value {
                            serde_json::Value::String(s) => s.clone(),
                            o => o.to_string(),
                        };
                        let name = self.l.opt(v.label.as_ref()).unwrap_or_else(|| id.clone());
                        (id, name)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn source_cards(&self, s: &LayoutSource) -> (Vec<Card>, Vec<Tile>) {
        if let Some(ids) = &s.ids {
            let cards = ids
                .iter()
                .filter_map(|id| self.entries.iter().find(|e| &e.id == id))
                .filter(|e| self.visible(e))
                .map(|e| self.card(e))
                .collect();
            return (cards, vec![]);
        }
        if let Some(q) = s.effective_query() {
            return (self.query(&q), vec![]);
        }
        if let Some(f) = &s.facet {
            return (vec![], self.facet_tiles(f));
        }
        // `personal` needs the profile `feeds` (not implemented): empty.
        (vec![], vec![])
    }

    fn content(&self, kind: &str, b: &ContentBlock) -> BlockView {
        let (items, mut tiles) = b
            .source
            .as_ref()
            .map(|s| self.source_cards(s))
            .unwrap_or_default();
        if kind == "category_tiles" && tiles.is_empty() {
            tiles = self
                .head
                .and_then(|h| h.categories.as_ref())
                .map(|cs| {
                    cs.iter()
                        .map(|c| Tile {
                            id: c.id.clone(),
                            name: self.l.text(&c.name),
                            filter: "category".into(),
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        BlockView {
            kind: kind.to_owned(),
            title: self.l.opt(b.title.as_ref()),
            text: self.l.opt(b.text.as_ref()),
            items,
            tiles,
            news: None,
            news_request: None,
            more: crate::pages::common_more(&b.common, None),
        }
    }

    pub(crate) fn blocks(&self, blocks: &[LayoutBlock], depth: u8) -> Vec<BlockView> {
        self.blocks_at(blocks, depth, None)
    }

    /// Blocks; `base`: position of the list in the document (`/tabs/0/blocks`).
    pub(crate) fn blocks_at(
        &self,
        blocks: &[LayoutBlock],
        depth: u8,
        base: Option<&str>,
    ) -> Vec<BlockView> {
        let mut out = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let at = base.map(|p| format!("{p}/{i}"));
            // The client skips unknown blocks (spec §6).
            let OpenTagged::Known(k) = b else { continue };
            // Draft and time window (change 2027-01-K1, secured time).
            if !fsip_protocol::page::layout_common(k).shown_at(self.now) {
                continue;
            }
            let (kind, cb) = match k {
                KnownLayoutBlock::Hero(c) => ("hero", c),
                KnownLayoutBlock::Featured(c) => ("featured", c),
                KnownLayoutBlock::Row(c) => ("row", c),
                KnownLayoutBlock::Grid(c) => ("grid", c),
                KnownLayoutBlock::List(c) => ("list", c),
                KnownLayoutBlock::CategoryTiles(c) => ("category_tiles", c),
                KnownLayoutBlock::Search(c) => ("search", c),
                KnownLayoutBlock::Text(c) => ("text", c),
                KnownLayoutBlock::Notice(c) => ("notice", c),
                KnownLayoutBlock::News(n) => {
                    // `store_view` loads the posts afterwards (async); without a feed the block is dropped.
                    out.push(BlockView {
                        kind: "news".into(),
                        title: self.l.opt(n.title.as_ref()),
                        text: None,
                        items: vec![],
                        tiles: vec![],
                        news: None,
                        news_request: Some((n.feed.to_string(), n.limit.unwrap_or(3).clamp(1, 10))),
                        more: crate::pages::common_more(&n.common, at),
                    });
                    continue;
                }
                KnownLayoutBlock::Repeat(r) => {
                    if depth > 0 {
                        continue; // no nested repeats
                    }
                    let mut values = self.facet_pairs(&r.for_each.facet);
                    if r.sort.as_ref() == Some(&SortKey::Title) {
                        values.sort_by_key(|(_, n)| n.to_lowercase());
                    }
                    let expanded = r.expand(&values);
                    out.extend(self.blocks(&expanded, depth + 1));
                    continue;
                }
                other => {
                    if let Some(v) = self.designed(other, at) {
                        out.push(v);
                    }
                    continue;
                }
            };
            let mut view = self.content(kind, cb);
            view.more.at = at;
            // Do not show empty rows from queries.
            let empty_list = matches!(kind, "row" | "grid" | "list" | "featured" | "hero")
                && view.items.is_empty();
            if !empty_list {
                out.push(view);
            }
        }
        out
    }
}

/// Start view (spec §6 "Layout", change 2027-01-J1) and whether "All items" is needed.
/// With a layout only `start` counts (if the item is missing or not visible, the
/// layout applies without `start`); without a layout exactly one main entry opens directly.
fn start_view(
    layout: Option<&Layout>,
    entries: &[EntrySummary],
    b: &Builder<'_>,
) -> (Option<String>, bool) {
    let visible: Vec<&EntrySummary> = entries.iter().filter(|e| b.visible(e)).collect();
    let start = match layout {
        Some(l) => l
            .start_item()
            .filter(|id| visible.iter().any(|e| e.id.as_str() == *id))
            .map(str::to_owned),
        None => {
            let mains: Vec<&&EntrySummary> = visible.iter().filter(|e| e.is_main()).collect();
            (mains.len() == 1).then(|| mains[0].id.to_string())
        }
    };
    let Some(start) = start else {
        return (None, false);
    };
    let reachable = |e: &EntrySummary| {
        e.id.as_str() == start
            || e.base().is_some_and(|x| x.as_str() == start)
            || e.companion_of.iter().flatten().any(|x| x.as_str() == start)
            || e.demo_of.as_ref().is_some_and(|x| x.as_str() == start)
    };
    let all = visible.iter().any(|e| !reachable(e));
    (Some(start), all)
}

impl<T: Transport> ClientCore<T> {
    /// Origin of a server's data (last verified snapshot, last connection).
    pub(crate) fn data_source(&self, rec: &ServerRecord) -> DataSource {
        let (status, last_ok) = self.connection_status(rec);
        let offline = status != crate::connection::ConnectionStatus::Connected;
        DataSource {
            snapshot_version: rec.snapshot.as_ref().map(|s| s.version),
            synced_at: last_ok,
            offline,
            last_error: if offline {
                self.connection_state(&rec.server_id)
                    .and_then(|s| s.error)
                    .or_else(|| rec.status.last_error.clone())
            } else {
                None
            },
        }
    }

    /// Accent color suggested by the server (layout from the verified cache, only `#rrggbb`).
    pub(crate) fn server_accent(&self, rec: &ServerRecord) -> Option<String> {
        let name = fsip_protocol::snapshot::names::LAYOUT;
        let fref = rec.files.get(name)?;
        let layout: Layout = self
            .db
            .cached(
                &rec.server_id,
                &crate::scope::CacheScope::public(),
                name,
                &fref.hash.to_string(),
            )
            .ok()
            .flatten()?;
        let a = layout.style?.accent?;
        crate::color::parse_hex(&a).map(crate::color::to_hex)
    }

    /// Icon of an item from the cached catalog (without network); empty
    /// if unknown or placeholder.
    /// Catalog entry from the cache (without network).
    pub(crate) fn cached_entry(
        &self,
        rec: &ServerRecord,
        item: &str,
    ) -> Option<fsip_protocol::catalog::EntrySummary> {
        let scope = crate::scope::CacheScope::public();
        let part = |n: u32| -> Option<CatalogPart> {
            let name = fsip_protocol::snapshot::names::catalog(n);
            let fref = rec.files.get(&name)?;
            self.db
                .cached(&rec.server_id, &scope, &name, &fref.hash.to_string())
                .ok()
                .flatten()
        };
        let head = part(0)?;
        let find = |p: &CatalogPart| {
            p.entries
                .iter()
                .flatten()
                .find(|e| e.id.as_str() == item)
                .cloned()
        };
        find(&head)
            .or_else(|| (1..=head.parts.unwrap_or(0)).find_map(|n| part(n).as_ref().and_then(find)))
    }

    pub(crate) fn cached_icon(&self, rec: &ServerRecord, item: &str) -> String {
        self.cached_entry(rec, item)
            .map(|e| icon_ref(&e.icon))
            .unwrap_or_default()
    }

    /// Neutral badge for cards: from the cached product page
    /// (country profile), otherwise from the catalog's `rating_age` (system "Alter"). Without
    /// a rating no badge; never a server image.
    pub(crate) fn card_rating(
        &self,
        rec: &ServerRecord,
        e: &fsip_protocol::EntrySummary,
        l: &Localizer,
    ) -> Option<crate::ratings::RatingView> {
        let name = fsip_protocol::snapshot::names::item(e.id.as_str());
        let page: Option<fsip_protocol::Item> = rec.files.get(&name).and_then(|f| {
            self.db
                .cached(
                    &rec.server_id,
                    &crate::scope::CacheScope::public(),
                    &name,
                    &f.hash.to_string(),
                )
                .ok()
                .flatten()
        });
        if let Some(page) = page {
            let profile = crate::country::profile_for(&self.country());
            return crate::country::decide(&page, &profile, l).rating;
        }
        let age = e.rating_age?;
        let r: fsip_protocol::AgeRating = serde_json::from_value(serde_json::json!({
            "system": "Alter", "type": "min_age", "value": age.to_string(), "min_age": age
        }))
        .ok()?;
        Some(crate::ratings::rating_view(&r, l, false))
    }

    /// Effective accent color of a server.
    /// Color of a store: only the store's own (layout), otherwise neutral. A
    /// previously chosen custom color no longer applies.
    pub(crate) fn accent_for(&self, rec: &ServerRecord) -> AccentView {
        crate::color::accent(None, self.server_accent(rec).as_deref(), &rec.server_id)
    }

    /// Entry of the server list.
    pub(crate) fn summary(&self, rec: &ServerRecord) -> ServerSummary {
        let l = Localizer::new(&self.languages());
        let ts = rec.timestamp.as_ref();
        // Only with an activated profile (declared or via policy/setting) a notice.
        let business = matches!(
            rec.manifest.access,
            Some(fsip_protocol::ServerAccess::Public | fsip_protocol::ServerAccess::PublicLogin)
        );
        let legal_missing = self
            .applied_profile(rec.manifest.legal.as_ref())
            .is_some_and(|a| a.active())
            && business
            && !rec
                .manifest
                .legal
                .as_ref()
                .is_some_and(fsip_protocol::Legal::has_operator_identity);
        let (connection, last_connected) = self.connection_status(rec);
        let transport = self
            .transport_block(rec)
            .and_then(|e| e.transport_refusal())
            .map(str::to_owned);
        let host = crate::servers::normalize_origin(&rec.origin)
            .map(|o| o.1)
            .unwrap_or_default();
        ServerSummary {
            id: rec.server_id.to_string(),
            origin: rec.origin.clone(),
            host,
            name: l.text(&rec.manifest.server.name),
            publisher: rec.manifest.server.publisher.clone(),
            badge: if rec.alarm.is_some() {
                "alarm"
            } else if transport.is_some() {
                "transport_not_allowed"
            } else if rec.key_check.is_some() {
                "key_check"
            } else if rec.managed {
                "managed"
            } else if rec.confirmed {
                "confirmed"
            } else {
                "unconfirmed"
            }
            .into(),
            status: ts
                .and_then(|t| t.status.as_ref())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    if ts.is_some() {
                        "ok".into()
                    } else {
                        "unknown".into()
                    }
                }),
            motd: ts.and_then(|t| l.opt(t.motd.as_ref())),
            maintenance: ts
                .and_then(|t| t.maintenance)
                .map(|m| (m.from.to_string(), m.to.map(|t| t.to_string()))),
            last_error: rec.status.last_error.clone(),
            alarm: rec.alarm.clone(),
            key_check: rec.key_check.clone().filter(|_| transport.is_none()),
            transport,
            clock_warning: rec.status.clock_warning,
            has_auth: rec.manifest.has_profile("auth") && rec.manifest.auth.is_some(),
            has_redeem: rec.manifest.has_profile("redeem") && rec.manifest.auth.is_some(),
            registration: rec
                .manifest
                .auth
                .as_ref()
                .is_some_and(fsip_protocol::server_manifest::AuthConfig::offers_registration),
            account_url: rec
                .manifest
                .server
                .account_url
                .clone()
                .filter(|u| u.starts_with("https://")),
            session: rec.account.state_name(),
            display_name: rec.account.display_name.clone(),
            access: rec.manifest.access.as_ref().map(ToString::to_string),
            legal_missing,
            snapshot_version: rec.snapshot.as_ref().map(|s| s.version),
            accent: self.accent_for(rec),
            server_accent: self.server_accent(rec),
            user_color: self.server_color(&rec.server_id).ok().flatten(),
            auto_color: crate::color::to_hex(crate::color::auto_color(&rec.server_id)),
            connection,
            last_connected,
            session_expires: rec.account.session_expires.map(|t| t.to_string()),
            auth_host: rec
                .manifest
                .auth
                .as_ref()
                .and_then(|a| url::Url::parse(&a.issuer).ok())
                .and_then(|u| u.host_str().map(str::to_owned)),
            terms_url: rec
                .manifest
                .legal
                .as_ref()
                .and_then(|l| l.terms_url.clone())
                .filter(|u| u.starts_with("https://")),
            privacy_url: rec
                .manifest
                .legal
                .as_ref()
                .and_then(|l| l.privacy_url.clone())
                .filter(|u| u.starts_with("https://")),
            background_updates: self.server_prefs(&rec.server_id).background_updates,
            background: self.background_plan(&rec.server_id, None),
            managed: rec.managed,
        }
    }

    fn library_map(&self, id: &ServerId) -> Result<BTreeMap<String, LibraryRecord>> {
        Ok(self
            .db
            .library::<LibraryRecord>()?
            .into_iter()
            .filter(|r| &r.server_id == id)
            .map(|r| (r.item_id.clone(), r))
            .collect())
    }

    /// Store page. Without a layout: all entries as a grid with search (spec §6).
    ///
    /// Only with a connection: first loads and verifies a fresh timestamp
    /// ([`ClientCore::connect`]); without a connection [`ClientError::NotConnected`].
    pub async fn store_view(&self, id: &ServerId, only_mine: bool) -> Result<StoreView> {
        self.connect(id, Freshness::Now).await?;
        let rec = self.record(id)?;
        if rec.snapshot.is_none() {
            return Err(ClientError::State("server not synced yet".into()));
        }
        let (head, entries) = self.catalog(id).await?;
        let l = self.localizer(id).await?;
        let mut ctx = self.ctx(id)?;
        let layout: Option<Layout> = ctx
            .target(self, fsip_protocol::snapshot::names::LAYOUT)
            .await?;
        self.finish(&mut ctx)?;
        let library = self.library_map(id)?;
        let b_cards = ClientCards {
            core: self,
            rec: &rec,
            l: &l,
            only_mine,
            library: &library,
            country: self.country(),
        };
        let b = Builder {
            cards: &b_cards,
            entries: &entries,
            head: head.as_ref(),
            l: &l,
            now: self.now(),
            tabs: layout
                .iter()
                .flat_map(|x| &x.tabs)
                .map(|t| (t.id.clone(), l.text(&t.title)))
                .collect(),
        };
        let tabs = match &layout {
            Some(layout) => layout
                .tabs
                .iter()
                .map(|t| TabView {
                    id: t.id.clone(),
                    title: l.text(&t.title),
                    blocks: b.blocks(&t.blocks, 0),
                })
                .collect(),
            None => vec![TabView {
                id: "all".into(),
                title: "All items".into(),
                blocks: vec![
                    BlockView {
                        kind: "search".into(),
                        title: None,
                        text: None,
                        items: vec![],
                        tiles: vec![],
                        news: None,
                        news_request: None,
                        more: Default::default(),
                    },
                    BlockView {
                        kind: "grid".into(),
                        title: None,
                        text: None,
                        items: entries
                            .iter()
                            .filter(|e| b.listed(e))
                            .map(|e| b.card(e))
                            .collect(),
                        tiles: vec![],
                        news: None,
                        news_request: None,
                        more: Default::default(),
                    },
                ],
            }],
        };
        let (start_item, all_items) = start_view(layout.as_ref(), &entries, &b);
        let mut tabs = tabs;
        // Ratings on tiles only if the store requests it in the layout (`tile.rating`).
        if layout
            .as_ref()
            .and_then(|l| l.tile.as_ref())
            .and_then(|t| t.rating)
            == Some(true)
        {
            let ids: Vec<String> = tabs
                .iter()
                .flat_map(|t| &t.blocks)
                .flat_map(|b| &b.items)
                .map(|c| c.item_id.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let scores = self.card_scores(id, &ids).await;
            for c in tabs
                .iter_mut()
                .flat_map(|t| t.blocks.iter_mut())
                .flat_map(|b| b.items.iter_mut())
            {
                c.score = scores.get(&c.item_id).cloned();
            }
        }
        let unlocked: Vec<crate::dto::UnlockedSection> = {
            let sections = Box::pin(self.hidden_sections(id)).await;
            let mut all = entries.clone();
            for s in &sections {
                all.extend(s.entries.iter().cloned());
            }
            let hb_cards = ClientCards {
                core: self,
                rec: &rec,
                l: &l,
                only_mine,
                library: &library,
                country: self.country(),
            };
            let hb = Builder {
                cards: &hb_cards,
                entries: &all,
                head: head.as_ref(),
                l: &l,
                now: self.now(),
                tabs: Vec::new(),
            };
            sections
                .into_iter()
                .map(|s| crate::dto::UnlockedSection {
                    kind: s.kind,
                    id: s.id,
                    title: s.title,
                    items: s
                        .entries
                        .iter()
                        .filter(|e| hb.visible(e))
                        .map(|e| hb.card(e))
                        .collect(),
                })
                .filter(|s| !s.items.is_empty())
                .collect()
        };
        let _ = self.collect_news(id).await;
        for tab in &mut tabs {
            let mut kept = Vec::new();
            for mut block in std::mem::take(&mut tab.blocks) {
                if let Some((feed, limit)) = block.news_request.take() {
                    let id_feed = fsip_protocol::ItemId::new(feed);
                    block.news = self
                        .news_section(id, &id_feed, None, limit as usize, &l)
                        .await
                        .ok()
                        .flatten();
                    if block.news.is_none() {
                        continue;
                    }
                }
                kept.push(block);
            }
            tab.blocks = kept;
        }
        Ok(StoreView {
            server_id: id.to_string(),
            server_name: l.text(&rec.manifest.server.name),
            accent: self.accent_for(&rec),
            source: self.data_source(&rec),
            start_item,
            all_items,
            tabs,
            catalog_items: entries.len(),
            sign_in_for: {
                let signed = matches!(rec.account.state_name().as_str(), "signed_in" | "offline");
                let has_members = unlocked.iter().any(|s| s.kind == "members");
                if signed || has_members {
                    None
                } else if rec.manifest.login_catalog() {
                    Some("store".to_owned())
                } else if rec.manifest.has_profile("realms") {
                    Some("members".to_owned())
                } else {
                    None
                }
            },
            unlocked,
            sorts: head
                .as_ref()
                .map(|h| {
                    h.effective_sorts()
                        .iter()
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Relations of a product page (spec §6 "Relations"): base, add-ons, extras,
    /// collection, demo and "More from this store" – only visible entries of the
    /// verified catalog; the client skips unknown IDs.
    pub(crate) async fn relations_view(
        &self,
        id: &ServerId,
        page: &fsip_protocol::Item,
    ) -> Result<crate::dto::RelationsView> {
        let rec = self.record(id)?;
        let (head, entries) = self.catalog(id).await?;
        let l = self.localizer(id).await?;
        let library = self.library_map(id)?;
        let b_cards = ClientCards {
            core: self,
            rec: &rec,
            l: &l,
            only_mine: false,
            library: &library,
            country: self.country(),
        };
        let b = Builder {
            cards: &b_cards,
            entries: &entries,
            head: head.as_ref(),
            l: &l,
            now: self.now(),
            tabs: Vec::new(),
        };
        let me = &page.entry.id;
        let find = |x: &fsip_protocol::ItemId| {
            entries.iter().find(|e| &e.id == x).filter(|e| b.visible(e))
        };
        let r = page.relations.clone().unwrap_or_default();
        let base = r.extends.as_ref().and_then(|e| e.first());
        let addons: Vec<Card> = r
            .addons
            .iter()
            .flatten()
            .filter_map(&find)
            .filter(|e| e.base() == Some(me))
            .map(|e| b.card(e))
            .collect();
        let extras: Vec<Card> = entries
            .iter()
            .filter(|e| b.visible(e))
            .filter(|e| e.companion_of.iter().flatten().any(|x| x == me))
            .map(|e| b.card(e))
            .collect();
        let mut seen: std::collections::BTreeSet<String> = addons
            .iter()
            .chain(&extras)
            .map(|c| c.item_id.clone())
            .collect();
        seen.insert(me.to_string());
        if let Some(bs) = base {
            seen.insert(bs.to_string());
        }
        let mut more: Vec<Card> = Vec::new();
        for e in r.related.iter().flatten().filter_map(&find) {
            if seen.insert(e.id.to_string()) {
                more.push(b.card(e));
            }
        }
        for e in entries.iter().filter(|e| b.listed(e) && e.is_main()) {
            if more.len() >= 12 {
                break;
            }
            if seen.insert(e.id.to_string()) {
                more.push(b.card(e));
            }
        }
        more.truncate(12);
        Ok(crate::dto::RelationsView {
            base: base.and_then(&find).map(|e| b.card(e)),
            base_installed: base.is_some_and(|x| library.contains_key(x.as_str())),
            addons,
            extras,
            contains: page
                .contains
                .iter()
                .flatten()
                .filter_map(&find)
                .map(|e| b.card(e))
                .collect(),
            more,
            demo: entries
                .iter()
                .filter(|e| b.visible(e))
                .find(|e| e.is_demo() && e.demo_of.as_ref() == Some(me))
                .map(|e| e.id.to_string()),
            full_version: page
                .entry
                .demo_of
                .as_ref()
                .and_then(&find)
                .map(|e| b.card(e)),
        })
    }

    /// Own sections of a product page (`page_blocks`, change 2027-01-K1):
    /// links only to visible content of the verified catalog.
    pub(crate) async fn page_view(
        &self,
        id: &ServerId,
        page: &fsip_protocol::Item,
    ) -> Result<Vec<BlockView>> {
        let Some(blocks) = page.page_blocks.as_deref().filter(|b| !b.is_empty()) else {
            return Ok(Vec::new());
        };
        let rec = self.record(id)?;
        let (head, entries) = self.catalog(id).await?;
        let l = self.localizer(id).await?;
        let library = self.library_map(id)?;
        let cards = ClientCards {
            core: self,
            rec: &rec,
            l: &l,
            only_mine: false,
            library: &library,
            country: self.country(),
        };
        let b = Builder {
            cards: &cards,
            entries: &entries,
            head: head.as_ref(),
            l: &l,
            now: self.now(),
            tabs: Vec::new(),
        };
        let mut out = b.page(blocks, "/page_blocks", 0);
        for v in &mut out {
            v.more.at = None;
            for c in &mut v.more.children {
                c.more.at = None;
            }
        }
        Ok(out)
    }

    /// `GET {pub}/search` (profile `search`); `None` on any error.
    async fn server_search(
        &self,
        id: &ServerId,
        q: &str,
        filter: Option<&Filter>,
    ) -> Option<Vec<fsip_protocol::ItemId>> {
        use base64::Engine as _;
        let ctx = self.ctx(id).ok()?;
        let mut url = format!("{}/search?q={}&limit=100", ctx.loc.public, enc(q));
        if let Some(f) = filter {
            let json = serde_json::to_vec(f).ok()?;
            url.push_str("&filter=");
            url.push_str(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json));
        }
        let bytes = fsip_delivery::Fetcher::fetch(&ctx.fetcher, &url, 1024 * 1024)
            .await
            .ok()?;
        let r: fsip_protocol::content::SearchResponse = serde_json::from_slice(&bytes).ok()?;
        Some(r.ids)
    }

    /// Search in a server's catalog (name, short text, tags) with an optional filter;
    /// with profile `search` via the server, otherwise locally. Only with a connection (a
    /// check within the last seconds is enough).
    pub async fn search(
        &self,
        id: &ServerId,
        q: &str,
        filter: Option<Filter>,
        only_mine: bool,
    ) -> Result<Vec<Card>> {
        self.connect(id, Freshness::Recent).await?;
        let rec = self.record(id)?;
        let (head, entries) = self.catalog(id).await?;
        let l = self.localizer(id).await?;
        let library = self.library_map(id)?;
        let b_cards = ClientCards {
            core: self,
            rec: &rec,
            l: &l,
            only_mine,
            library: &library,
            country: self.country(),
        };
        let b = Builder {
            cards: &b_cards,
            entries: &entries,
            head: head.as_ref(),
            l: &l,
            now: self.now(),
            tabs: Vec::new(),
        };
        let needle = q.trim().to_lowercase();
        // Profile `search` (spec §6): the server searches; hits are matched against the verified
        // catalog (only known entries, visibility as locally). If
        // the server fails, the client searches locally.
        if !needle.is_empty() && rec.manifest.profiles.contains_key("search") {
            if let Some(ids) = self.server_search(id, q.trim(), filter.as_ref()).await {
                let by_id: BTreeMap<&str, &EntrySummary> =
                    entries.iter().map(|e| (e.id.as_str(), e)).collect();
                return Ok(ids
                    .iter()
                    .filter_map(|i| by_id.get(i.as_str()).copied())
                    .filter(|e| b.visible(e))
                    .take(200)
                    .map(|e| b.card(e))
                    .collect());
            }
        }
        Ok(entries
            .iter()
            .filter(|e| b.listed(e))
            .filter(|e| filter.as_ref().is_none_or(|f| matches(e, f, &l)))
            .filter(|e| {
                needle.is_empty()
                    || l.text(&e.name).to_lowercase().contains(&needle)
                    || l.text(&e.summary).to_lowercase().contains(&needle)
                    || e.tags
                        .iter()
                        .flatten()
                        .any(|t| l.text(t).to_lowercase().contains(&needle))
            })
            .take(200)
            .map(|e| b.card(e))
            .collect())
    }

    /// Image from `{pub}/assets/{hash}` as a `data:` URL – hash verified, raster images only
    /// (no SVG: it could contain scripts).
    pub async fn asset(&self, id: &ServerId, hash: &str) -> Result<String> {
        let h: fsip_protocol::Sha256Hash = hash
            .parse()
            .map_err(|_| ClientError::NotFound(format!("Asset {hash}")))?;
        let ctx = self.ctx(id)?;
        let bytes = self
            .fetch_object(&ctx, "assets", &h, 8 * 1024 * 1024)
            .await?;
        if !h.matches(&bytes) {
            return Err(fsip_delivery::DeliveryError::HashMismatch {
                what: "Asset",
                expected: h,
                actual: fsip_protocol::Sha256Hash::of(&bytes),
            }
            .into());
        }
        let mime =
            sniff_image(&bytes).ok_or_else(|| ClientError::Unsupported("Bildformat".into()))?;
        Ok(format!("data:{mime};base64,{}", crate::core::b64(&bytes)))
    }
}

/// Detects PNG, JPEG, GIF, WebP by the first bytes.
pub fn sniff_image(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Percent-encoding for query parameters (RFC 3986, unreserved characters stay).
fn enc(s: &str) -> String {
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
