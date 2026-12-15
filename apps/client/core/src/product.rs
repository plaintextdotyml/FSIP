//! Product page (spec §6, spec §10, appendix B4).

use fsip_protocol::snapshot::names;
use fsip_protocol::{Blocks, Item, KnownBlock, OpenTagged, ReleaseList, ServerId};

use crate::core::ClientCore;
use crate::country::profile_for;
use crate::dto::{Card, InstalledView, ProductView, TextBlock};
use crate::error::{ClientError, Result};
use crate::library::{LibraryRecord, release_info, select_release};
use crate::net::Transport;
use crate::text::Localizer;

fn host_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    (u.scheme() == "https").then(|| u.host_str().map(str::to_owned))?
}

fn tb(kind: &str, text: Option<String>) -> TextBlock {
    TextBlock {
        kind: kind.into(),
        text,
        items: vec![],
        ordered: false,
        url: None,
        host: None,
        asset: None,
    }
}

/// Description blocks as plain text (spec §6: no HTML).
pub fn text_blocks(blocks: &Blocks, l: &Localizer) -> Vec<TextBlock> {
    blocks
        .iter()
        .map(|b| match b {
            OpenTagged::Known(k) => match k {
                KnownBlock::Heading { text, .. } => tb("heading", Some(l.text(text))),
                KnownBlock::Paragraph { text } => tb("paragraph", Some(l.text(text))),
                KnownBlock::Notice { text, .. } => tb("notice", Some(l.text(text))),
                KnownBlock::Code { code, .. } => tb("code", Some(code.clone())),
                KnownBlock::List { items, ordered } => TextBlock {
                    items: items.iter().map(|i| vec![l.text(i)]).collect(),
                    ordered: ordered.unwrap_or(false),
                    ..tb("list", None)
                },
                KnownBlock::Table { header, rows } => TextBlock {
                    items: header
                        .iter()
                        .map(|h| h.iter().map(|c| l.text(c)).collect())
                        .chain(rows.iter().map(|r| r.iter().map(|c| l.text(c)).collect()))
                        .collect(),
                    ..tb("table", None)
                },
                KnownBlock::Link { url, text } => match host_of(url) {
                    Some(host) => TextBlock {
                        url: Some(url.clone()),
                        host: Some(host),
                        ..tb("link", l.opt(text.as_ref()).or_else(|| Some(url.clone())))
                    },
                    None => tb("paragraph", l.opt(text.as_ref())),
                },
                KnownBlock::Image { asset, alt, .. } => TextBlock {
                    asset: Some(asset.to_string()),
                    ..tb("image", Some(l.text(alt)))
                },
                KnownBlock::Video { alt, .. } => tb("video", l.opt(alt.as_ref())),
            },
            OpenTagged::Unknown(_) => tb("unsupported", None),
        })
        .collect()
}

/// Purchase and legal details of a product page.
struct CommerceBits {
    price: Option<crate::legal::PriceView>,
    market: fsip_protocol::markets::MarketVerdict,
    blocked: Option<String>,
    basis: Option<String>,
    notes: Vec<String>,
    links: Vec<crate::legal::LegalLink>,
    report_contact: Option<String>,
    profile: Option<crate::legal::ProfileInfo>,
}

#[allow(clippy::too_many_arguments)]
fn commerce_bits(
    page: &Item,
    legal: Option<&fsip_protocol::Legal>,
    markets: Option<&fsip_protocol::markets::MarketsBlock>,
    public: bool,
    reports: bool,
    commerce: bool,
    country: &str,
    applied: Option<crate::legal::Applied>,
    langs: &[String],
) -> CommerceBits {
    use fsip_protocol::markets::MarketVerdict;
    let price = match &page.entry.price_hint {
        Some(fsip_protocol::catalog::PriceHint::Price(p)) => Some(p.clone()),
        _ => None,
    };
    let market = crate::legal::entry_verdict(&page.entry, markets, legal, country);
    let sells = page.entry.access == fsip_protocol::ItemAccess::Purchase
        || page.external_purchase_url.is_some()
        || (commerce && page.offers.as_ref().is_some_and(|o| !o.is_empty()));
    let mut gate = crate::legal::PurchaseGate::default();
    if sells {
        let conds = crate::legal::client_conditions(
            legal,
            public,
            true,
            Some(&page.entry.kind.to_string()),
            false,
        );
        gate = crate::legal::purchase_gate(applied.as_ref(), legal, price.as_ref(), &conds);
    }
    if market == MarketVerdict::NoSale && !crate::legal::entry_free(&page.entry) {
        gate.blocked = Some("no_sale".into());
        gate.basis = None;
    }
    // Art. 16 DSA (reporting) only for third-party content (hosting service); `reports` always.
    let report_contact = if reports {
        Some("reports".into())
    } else if legal.and_then(|l| l.dsa.as_ref()).and_then(|d| d.hosting) == Some(true) {
        legal
            .and_then(|lg| lg.contact_points.as_ref())
            .and_then(|cs| cs.iter().find(|c| c.audience.as_deref() == Some("users")))
            .and_then(|c| c.email.clone().or_else(|| c.url.clone()))
    } else {
        None
    };
    CommerceBits {
        price: price
            .as_ref()
            .map(|p| crate::legal::price_view(p, applied.as_ref(), langs)),
        market,
        blocked: gate.blocked,
        basis: gate.basis,
        notes: gate.notes,
        links: crate::legal::links(legal, applied.as_ref(), langs),
        report_contact,
        profile: applied.map(|a| a.info),
    }
}

impl<T: Transport> ClientCore<T> {
    /// Product page of an item. Items prohibited in the country (`refused`) do not appear.
    /// Only with a connection (a check within the last seconds is enough); without a connection
    /// the library shows [`Self::installed_view`].
    pub async fn product(&self, id: &ServerId, item: &str) -> Result<ProductView> {
        self.connect(id, crate::connection::Freshness::Recent)
            .await?;
        let l = self.localizer(id).await?;
        let mut ctx = self.ctx(id)?;
        let page: Item = ctx
            .target(self, &names::item(item))
            .await?
            .ok_or_else(|| ClientError::NotFound(format!("{item} is no longer available")))?;
        let list: Option<ReleaseList> = ctx.target(self, &names::releases(item)).await?;
        let mut downloads_ok = Ok(());
        if let (Some(ts), Some(snap)) = (ctx.rec.timestamp.clone(), ctx.rec.snapshot.clone()) {
            downloads_ok = ctx.v.downloads_allowed(&ts, &snap);
        }
        self.finish(&mut ctx)?;
        let rec = ctx.rec;
        if page.entry.id.as_str() != item {
            return Err(ClientError::Trust(fsip_trust::TrustError::Binding(
                "Produktseite".into(),
            )));
        }
        let profile = profile_for(&self.country());
        let badges_on = self.policy.ui.server_rating_badges
            && self.ui_prefs().map(|u| u.rating_badges).unwrap_or(true);
        let mut age = crate::country::decide_with(&page, &profile, &l, badges_on);
        age.badge_image = self.badge_image(id, &age).await;
        if age.refused {
            return Err(ClientError::Blocked("not available in this country".into()));
        }
        let lib: Option<LibraryRecord> = self.db.library_entry(id, item)?;
        let country = self.country();
        let langs = self.languages();
        let bits = commerce_bits(
            &page,
            rec.manifest.legal.as_ref(),
            rec.manifest.markets.as_ref(),
            crate::legal::is_public(&rec.manifest),
            rec.manifest.has_profile("reports"),
            rec.manifest.has_profile("commerce"),
            &country,
            self.applied_profile(rec.manifest.legal.as_ref()),
            &langs,
        );
        let outside_market =
            lib.is_none() && bits.market == fsip_protocol::markets::MarketVerdict::NotAvailable;
        let seed = self.rollout_seed(&rec);
        let channel = list
            .as_ref()
            .and_then(|l| l.default_channel.clone())
            .unwrap_or_else(|| "stable".into());
        let chosen = list.as_ref().and_then(|lst| {
            select_release(lst, &channel, &seed, &self.cfg.host).map(|(r, _)| (lst, r))
        });
        let runs_here = self.cfg.host.matches(page.entry.platforms.as_deref());
        let blocked_reason = if outside_market {
            Some(format!("not available in your country ({country})"))
        } else if let Some(e) = self.transport_block(&rec) {
            Some(e.to_string())
        } else if let Some(a) = rec.download_block() {
            Some(a)
        } else if !page.entry.kind.is_known() {
            Some(format!("content type {} is not supported", page.entry.kind))
        } else if let Err(e) = downloads_ok {
            Some(format!("no new downloads: {e}"))
        } else if chosen.is_none() {
            Some(format!("no release for {}", self.cfg.host.label()))
        } else {
            None
        };
        let platforms = page
            .entry
            .platforms
            .iter()
            .flatten()
            .map(|p| format!("{}/{}", p.os, p.arch))
            .collect();
        let card = Card {
            score: None,
            server_id: id.to_string(),
            item_id: item.to_owned(),
            name: l.text(&page.entry.name),
            summary: l.text(&page.entry.summary),
            kind: page.entry.kind.to_string(),
            kind_supported: page.entry.kind.is_known(),
            game: page.entry.is_game(),
            runs_here,
            icon: crate::view::icon_ref(&page.entry.icon),
            access: page.entry.access.to_string(),
            price: None,
            installed: lib.is_some(),
            update_available: lib.as_ref().is_some_and(|r| r.update.is_some()),
            rating: age.rating.clone().map(|mut r| {
                r.badge = None;
                r
            }),
        };
        Ok(ProductView {
            card,
            publisher: page.publisher.clone(),
            developer: page.developer.clone(),
            description: text_blocks(&page.description, &l),
            age,
            platforms,
            release: chosen.map(|(lst, r)| release_info(lst, r, &l)),
            installable: blocked_reason.is_none() && lib.is_none(),
            blocked_reason,
            purchase_blocked: bits.blocked,
            purchase_basis: bits.basis,
            purchase_notes: bits.notes,
            price: bits.price,
            market: bits.market,
            legal_links: bits.links,
            profile: bits.profile,
            offers: if rec.manifest.has_profile("commerce") && !outside_market {
                page.offers.clone().unwrap_or_default()
            } else {
                Vec::new()
            },
            edition: page.entry.edition.clone(),
            demo_of: page.entry.demo_of.as_ref().map(ToString::to_string),
            not_in_country: outside_market.then(|| country.clone()),
            external_purchase: page
                .external_purchase_url
                .as_ref()
                .filter(|_| !outside_market)
                .and_then(|u| host_of(u).map(|h| (u.clone(), h))),
            license: page
                .legal
                .as_ref()
                .and_then(|lg| l.opt(lg.license.as_ref())),
            seller: page
                .legal
                .as_ref()
                .and_then(|lg| lg.seller.as_ref())
                .map(|s| s.name.clone()),
            support_until: page
                .legal
                .as_ref()
                .and_then(|lg| lg.support_until)
                .map(|t| t.to_string()),
            report_contact: bits.report_contact,
            launches: lib
                .as_ref()
                .map(|r| crate::library::launch_views(&r.current, &l))
                .unwrap_or_default(),
            verified_publisher: lib.and_then(|r| r.current.publisher),
            source: self.data_source(&rec),
            accent: self.accent_for(&rec),
            relations: self.relations_view(id, &page).await.unwrap_or_default(),
            news: match &page.news {
                Some(n) => self
                    .news_section(id, &n.feed, Some(item), 3, &l)
                    .await
                    .ok()
                    .flatten(),
                None => None,
            },
            rating: self.rating_view(id, &page).await,
            page: self.page_view(id, &page).await.unwrap_or_default(),
        })
    }

    /// Loads and verifies the server's label image; `None` on any error
    /// (the frame is dropped without a message, server guide §4).
    async fn badge_image(
        &self,
        id: &ServerId,
        age: &crate::country::AgeDecision,
    ) -> Option<String> {
        let b = age.rating.as_ref()?.badge.as_ref()?;
        let url = self.asset(id, &b.asset).await.ok()?;
        let bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            url.split_once(",")?.1,
        )
        .ok()?;
        crate::ratings::badge_data_url(&bytes, b)
    }

    /// Details of an installed item without network (product page from the library
    /// when the store is not connected): name, version, location and the changes
    /// of the installed version from the cached, verified release list.
    pub fn installed_view(&self, id: &ServerId, item: &str) -> Result<InstalledView> {
        let lib = self.lib(id, item)?;
        let rec = self.load_server(id)?;
        let l = Localizer::new(&self.languages());
        let changelog = rec
            .as_ref()
            .and_then(|r| {
                let name = names::releases(item);
                let fref = r.files.get(&name)?;
                self.db
                    .cached::<ReleaseList>(
                        id,
                        &crate::scope::CacheScope::public(),
                        &name,
                        &fref.hash.to_string(),
                    )
                    .ok()
                    .flatten()
            })
            .filter(|list| list.item.as_str() == item)
            .and_then(|list| {
                list.by_seq(lib.current.seq)
                    .map(|r| release_info(&list, r, &l).changelog)
            })
            .unwrap_or_default();
        Ok(InstalledView {
            server_id: id.to_string(),
            server_name: rec
                .as_ref()
                .map(|r| l.text(&r.manifest.server.name))
                .unwrap_or_else(|| "Removed server".into()),
            origin: rec.as_ref().map(|r| r.origin.clone()),
            item_id: item.to_owned(),
            name: lib.name.clone(),
            icon: rec
                .as_ref()
                .map(|r| self.cached_icon(r, item))
                .unwrap_or_default(),
            version: lib.current.version.clone(),
            channel: lib.current.channel.clone(),
            install_dir: lib.install_dir.display().to_string(),
            installed_at: lib.installed_at,
            changelog,
            launchable: lib
                .current
                .manifest()
                .ok()
                .and_then(|m| m.launch)
                .is_some_and(|v| !v.is_empty()),
            accent: rec.as_ref().map(|r| self.accent_for(r)),
            last_connected: rec.as_ref().and_then(|r| self.connection_status(r).1),
        })
    }
}

/// Inputs for [`preview`].
#[derive(Debug, Clone)]
pub struct PreviewInput<'a> {
    /// Server ID (for images and accent color).
    pub server_id: &'a ServerId,
    /// Entries of the store (targets of links in `page_blocks`).
    pub entries: &'a [fsip_protocol::EntrySummary],
    /// Product page (not yet signed, from the project).
    pub page: &'a Item,
    /// Release list.
    pub releases: Option<&'a ReleaseList>,
    /// Languages in order.
    pub languages: &'a [String],
    /// Country (markets, age rating, country profile).
    pub country: &'a str,
    /// Accent color of the store (`#rrggbb`).
    pub accent: Option<&'a str>,
    /// Legal details of the server.
    pub legal: Option<&'a fsip_protocol::Legal>,
    /// The server offers `reports`.
    pub reports: bool,
    /// The server offers `commerce` (purchase in the client).
    pub commerce: bool,
    /// Market rules of the store.
    pub markets: Option<&'a fsip_protocol::markets::MarketsBlock>,
}

/// Product page as the client would show it – without a server, without a library
/// (preview in FSIP Studio). Same rules as [`ClientCore::product`]: text
/// blocks, age rating per country profile, markets, legal details, newest release.
pub fn preview(i: &PreviewInput<'_>) -> ProductView {
    let l = Localizer::new(i.languages);
    let page = i.page;
    let profile = profile_for(i.country);
    let age = crate::country::decide_with(page, &profile, &l, false);
    let applied = crate::legal::applied_for(
        i.country,
        i.legal,
        &fsip_policy::Policy::default(),
        false,
        i.languages,
        fsip_protocol::UtcTime::now_system().unix(),
    );
    let bits = commerce_bits(
        page,
        i.legal,
        i.markets,
        true,
        i.reports,
        i.commerce,
        i.country,
        applied,
        i.languages,
    );
    let outside = bits.market == fsip_protocol::markets::MarketVerdict::NotAvailable;
    let release = i.releases.and_then(|lst| {
        let channel = lst
            .default_channel
            .clone()
            .unwrap_or_else(|| "stable".into());
        lst.releases
            .iter()
            .filter(|r| lst.channel_of(r).unwrap_or("stable") == channel && !lst.is_revoked(r.seq))
            .max_by_key(|r| r.seq)
            .map(|r| release_info(lst, r, &l))
    });
    let platforms = page
        .entry
        .platforms
        .iter()
        .flatten()
        .map(|p| format!("{}/{}", p.os, p.arch))
        .collect();
    let card = Card {
        score: None,
        server_id: i.server_id.to_string(),
        item_id: page.entry.id.to_string(),
        name: l.text(&page.entry.name),
        summary: l.text(&page.entry.summary),
        kind: page.entry.kind.to_string(),
        kind_supported: page.entry.kind.is_known(),
        game: page.entry.is_game(),
        runs_here: true,
        icon: crate::view::icon_ref(&page.entry.icon),
        access: page.entry.access.to_string(),
        price: crate::view::price_text(&page.entry, &l),
        installed: false,
        update_available: false,
        rating: age.rating.clone().map(|mut r| {
            r.badge = None;
            r
        }),
    };
    ProductView {
        card,
        publisher: page.publisher.clone(),
        developer: page.developer.clone(),
        description: text_blocks(&page.description, &l),
        age,
        platforms,
        installable: release.is_some() && !outside,
        blocked_reason: release.is_none().then(|| "no release yet".to_owned()),
        release,
        purchase_blocked: bits.blocked,
        purchase_basis: bits.basis,
        purchase_notes: bits.notes,
        price: bits.price,
        market: bits.market,
        legal_links: bits.links,
        profile: bits.profile,
        offers: if i.commerce && !outside {
            page.offers.clone().unwrap_or_default()
        } else {
            Vec::new()
        },
        edition: page.entry.edition.clone(),
        demo_of: page.entry.demo_of.as_ref().map(ToString::to_string),
        not_in_country: outside.then(|| i.country.to_owned()),
        external_purchase: page
            .external_purchase_url
            .as_ref()
            .filter(|_| !outside)
            .and_then(|u| host_of(u).map(|h| (u.clone(), h))),
        license: page
            .legal
            .as_ref()
            .and_then(|lg| l.opt(lg.license.as_ref())),
        seller: page
            .legal
            .as_ref()
            .and_then(|lg| lg.seller.as_ref())
            .map(|s| s.name.clone()),
        support_until: page
            .legal
            .as_ref()
            .and_then(|lg| lg.support_until)
            .map(|t| t.to_string()),
        report_contact: bits.report_contact,
        verified_publisher: None,
        source: crate::dto::DataSource {
            snapshot_version: None,
            synced_at: None,
            offline: false,
            last_error: None,
        },
        accent: crate::color::accent(None, i.accent, i.server_id),
        relations: crate::dto::RelationsView::default(),
        news: None,
        rating: None,
        launches: Vec::new(),
        page: crate::pages::preview_page(
            page.page_blocks.as_deref().unwrap_or_default(),
            &crate::pages::PreviewInput {
                server_id: &i.server_id.to_string(),
                entries: i.entries,
                head: None,
                languages: i.languages,
                strings: &[],
                now: fsip_protocol::UtcTime::now_system().unix(),
            },
        ),
    }
}
