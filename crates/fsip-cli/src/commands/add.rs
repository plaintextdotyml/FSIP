//! `fsip add`: register or update an item (product page, images).

use std::path::{Path, PathBuf};

use fsip_protocol::catalog::EntrySummary;
use fsip_protocol::{
    AgeRating, ContentKind, Item, ItemAccess, ItemId, KnownBlock, LocalizedText, OpenTagged,
    RatingBinding, RatingSourceMethod, Sha256Hash,
};

use crate::error::{CliError, Result};
use crate::fsutil;
use crate::markdown::{self, ImageRef};
use crate::project::Project;

/// Built-in default icon (16×16 PNG) if none is given.
pub const DEFAULT_ICON: &[u8] = include_bytes!("../../assets/default-icon.png");

/// Inputs for `fsip add`. `None` means: leave unchanged when updating.
#[derive(Debug, Clone)]
pub struct AddOptions {
    /// Item-ID.
    pub item: ItemId,
    /// Item kind.
    pub kind: Option<String>,
    /// Name.
    pub name: Option<String>,
    /// Short text.
    pub summary: Option<String>,
    /// Description as a Markdown file.
    pub description: Option<PathBuf>,
    /// Icon file.
    pub icon: Option<PathBuf>,
    /// Access (`free`, `purchase`, …).
    pub access: Option<String>,
    /// Publisher.
    pub publisher: Option<String>,
    /// Developer.
    pub developer: Option<String>,
    /// Categories.
    pub categories: Vec<String>,
    /// Tags.
    pub tags: Vec<String>,
    /// Purchase page for selling without a backend (spec §8).
    pub external_purchase_url: Option<String>,
    /// Age ratings as a JSON file (list `age_ratings`, spec §10).
    pub age_ratings: Option<PathBuf>,
    /// Official rating label as PNG per system (`USK=usk-16.png`, B.6 `label.badge`).
    pub rating_badges: Vec<(String, PathBuf)>,
    /// Alt text of the label per system (`USK=Official age rating: USK 16`).
    pub rating_badge_alts: Vec<(String, String)>,
    /// Markets (`DE`, `AT`, `EU`, `*`; change 2027-01-F). `Some(vec![])` or `["*"]` removes the setting.
    pub markets: Option<Vec<String>>,
    /// Images for the product page (file, alt text); replaces the existing ones.
    pub media: Option<Vec<(PathBuf, String)>>,
    /// Age ratings directly (instead of a file); `Some(vec![])` removes them.
    pub age_ratings_value: Option<Vec<AgeRating>>,
    /// Price for the catalog (gross, e.g. `("19.99", "EUR")`); `Some(None)` removes it.
    pub price_gross: Option<Option<(String, String)>>,
    /// Offers (`offers`, IDs from `{pub}/offers/{id}`); `Some(vec![])` removes them.
    pub offers: Option<Vec<String>>,
    /// Relations (change 2027-01-J1); `None` per field = unchanged.
    pub relations: RelationEdit,
}

/// Change to an item's relations. `Some(None)`/`Some(vec![])` removes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelationEdit {
    /// Add-on for this base (`extends`); also adds the item to the base's `addons`.
    pub extends: Option<Option<ItemId>>,
    /// Folder in the base's install folder (only with `extends`).
    pub target_dir: Option<Option<String>>,
    /// Extra for these items (`companion_of`).
    pub companion_of: Option<Vec<ItemId>>,
    /// Related items (`related`).
    pub related: Option<Vec<ItemId>>,
    /// Contained items of a collection (`contains`).
    pub contains: Option<Vec<ItemId>>,
}

impl AddOptions {
    /// Empty change for `item` (everything stays as it is).
    pub fn for_item(item: ItemId) -> Self {
        Self {
            item,
            kind: None,
            name: None,
            summary: None,
            description: None,
            icon: None,
            access: None,
            publisher: None,
            developer: None,
            categories: Vec::new(),
            tags: Vec::new(),
            external_purchase_url: None,
            age_ratings: None,
            rating_badges: Vec::new(),
            rating_badge_alts: Vec::new(),
            markets: None,
            media: None,
            age_ratings_value: None,
            price_gross: None,
            offers: None,
            relations: RelationEdit::default(),
        }
    }
}

/// Result: `true` = newly created.
pub fn run(p: &Project, o: &AddOptions) -> Result<bool> {
    let path = p.item_path(&o.item);
    let existing: Option<Item> = fsutil::read_json_opt(&path)?;
    let created = existing.is_none();
    let mut item = match existing {
        Some(i) => i,
        None => new_item(p, o)?,
    };
    let old_base = item
        .relations
        .as_ref()
        .and_then(|r| r.extends.as_ref())
        .and_then(|e| e.first())
        .cloned();
    apply(p, &mut item, o)?;
    apply_relations(&mut item, &o.relations)?;
    check(&item)?;
    let new_base = item
        .relations
        .as_ref()
        .and_then(|r| r.extends.as_ref())
        .and_then(|e| e.first())
        .cloned();
    if old_base != new_base {
        // Mutuality (spec §6 "Relations" item 2): the base lists its add-ons.
        if let Some(b) = &old_base {
            set_addon(p, b, &o.item, false)?;
        }
        if let Some(b) = &new_base {
            set_addon(p, b, &o.item, true)?;
        }
    }
    for w in rating_warnings(item.age_ratings.as_deref().unwrap_or_default()) {
        eprintln!("Warning: {w}");
    }
    fsutil::write_json_pretty(&path, &item)?;
    Ok(created)
}

fn new_item(p: &Project, o: &AddOptions) -> Result<Item> {
    crate::project::check_new_item_id(&o.item)?;
    let name = o
        .name
        .clone()
        .ok_or_else(|| CliError::Usage("a new item needs --name".into()))?;
    let kind = o
        .kind
        .clone()
        .ok_or_else(|| CliError::Usage("a new item needs --kind (app, document, …)".into()))?;
    let publisher = p.config.server.publisher.clone().unwrap_or_else(|| {
        p.config
            .server
            .name
            .resolve(&["de"])
            .unwrap_or("")
            .to_owned()
    });
    let icon = store_asset(p, DEFAULT_ICON)?;
    Ok(Item {
        entry: EntrySummary {
            id: o.item.clone(),
            kind: ContentKind::parse(&kind),
            name: name.as_str().into(),
            summary: name.as_str().into(),
            icon,
            access: ItemAccess::Free,
            categories: None,
            tags: None,
            facets: None,
            updated: None,
            released: None,
            markets_exclude: None,
            edition: None,
            demo_of: None,
            extends: None,
            companion_of: None,
            price_hint: None,
            rating_age: None,
            platforms: None,
            markets: None,
        },
        version: None,
        publisher: publisher.clone(),
        developer: publisher,
        description: vec![OpenTagged::Known(KnownBlock::Paragraph {
            text: name.as_str().into(),
        })],
        media: None,
        requirements: None,
        relations: None,
        age_rating: None,
        age_ratings: None,
        target_audience: None,
        legal: None,
        attestations: None,
        offers: None,
        drm: None,
        url: None,
        external_purchase_url: None,
        adult_only: None,
        target_dir: None,
        contains: None,
        news: None,
        feedback: None,
        page_blocks: None,
    })
}

fn non_empty(v: &[ItemId]) -> Option<Vec<ItemId>> {
    (!v.is_empty()).then(|| v.to_vec())
}

/// Sets the relations of an item per `edit` (catalog and product page alike).
pub fn apply_relations(item: &mut Item, edit: &RelationEdit) -> Result<()> {
    let mut r = item.relations.take().unwrap_or_default();
    if let Some(base) = &edit.extends {
        if base.as_ref() == Some(&item.entry.id) {
            return Err(CliError::Usage("an item cannot extend itself".into()));
        }
        r.extends = base.clone().map(|b| vec![b]);
        if base.is_none() {
            item.target_dir = None;
        }
    }
    if let Some(t) = &edit.target_dir {
        if let Some(dir) = t {
            fsip_delivery::SafeRelPath::parse_dir(dir)
                .map_err(|e| CliError::Usage(format!("--target-dir {dir:?}: {e}")))?;
        }
        item.target_dir = t.clone().filter(|d| !d.trim().is_empty());
    }
    if let Some(v) = &edit.companion_of {
        r.companion_of = non_empty(v);
    }
    if let Some(v) = &edit.related {
        r.related = non_empty(v);
    }
    if let Some(v) = &edit.contains {
        item.contains = non_empty(v);
    }
    item.entry.extends = r.extends.clone();
    item.entry.companion_of = r.companion_of.clone();
    item.relations = (r != fsip_protocol::item::Relations::default()).then_some(r);
    Ok(())
}

/// Adds `addon` to or removes it from the base's `addons` (the base lists its add-ons).
pub fn set_addon(p: &Project, base: &ItemId, addon: &ItemId, on: bool) -> Result<()> {
    let path = p.item_path(base);
    let Some(mut b): Option<Item> = fsutil::read_json_opt(&path)? else {
        if on {
            return Err(CliError::Usage(format!(
                "base {base} does not exist in this project"
            )));
        }
        return Ok(());
    };
    let mut r = b.relations.take().unwrap_or_default();
    let mut list = r.addons.take().unwrap_or_default();
    list.retain(|x| x != addon);
    if on {
        list.push(addon.clone());
    }
    r.addons = (!list.is_empty()).then_some(list);
    b.relations = (r != fsip_protocol::item::Relations::default()).then_some(r);
    fsutil::write_json_pretty(&path, &b)
}

fn apply(p: &Project, item: &mut Item, o: &AddOptions) -> Result<()> {
    let e = &mut item.entry;
    if let Some(k) = &o.kind {
        e.kind = ContentKind::parse(k);
    }
    if let Some(n) = &o.name {
        e.name = n.as_str().into();
    }
    if let Some(a) = &o.access {
        e.access = ItemAccess::parse(a);
    }
    if !o.categories.is_empty() {
        e.categories = Some(o.categories.clone());
    }
    if !o.tags.is_empty() {
        e.tags = Some(o.tags.iter().map(|t| t.as_str().into()).collect());
    }
    if let Some(icon) = &o.icon {
        let bytes = fsutil::read(icon)?;
        check_image(&bytes, MAX_ICON_BYTES)
            .map_err(|e| CliError::Usage(format!("Icon {}: {e}", icon.display())))?;
        e.icon = store_asset(p, &bytes)?;
    }
    if let Some(md_path) = &o.description {
        let md = std::fs::read_to_string(md_path).map_err(|source| CliError::Io {
            path: md_path.clone(),
            source,
        })?;
        let base = md_path.parent().unwrap_or(Path::new("."));
        item.description = markdown::to_blocks(&md, |img: &ImageRef| {
            store_asset(p, &fsutil::read(&base.join(&img.path))?)
        })?;
        if o.summary.is_none() {
            if let Some(s) = markdown::first_paragraph(&md, 200) {
                item.entry.summary = LocalizedText::Plain(s);
            }
        }
    }
    if let Some(s) = &o.summary {
        item.entry.summary = s.as_str().into();
    }
    if let Some(v) = &o.publisher {
        item.publisher = v.clone();
    }
    if let Some(v) = &o.developer {
        item.developer = v.clone();
    }
    if let Some(u) = &o.external_purchase_url {
        item.external_purchase_url = Some(u.clone());
    }
    if let Some(path) = &o.age_ratings {
        let ratings: Vec<AgeRating> = fsutil::read_json_opt(path)?
            .ok_or_else(|| CliError::Usage(format!("{} missing", path.display())))?;
        item.entry.rating_age = catalog_min_age(&ratings);
        item.age_ratings = Some(ratings);
    }
    if let Some(ratings) = &o.age_ratings_value {
        item.entry.rating_age = catalog_min_age(ratings);
        item.age_ratings = (!ratings.is_empty()).then(|| ratings.clone());
    }
    for (system, file) in &o.rating_badges {
        attach_badge(p, item, system, file, &o.rating_badge_alts)?;
    }
    if let Some(m) = &o.markets {
        let all = m.is_empty() || m.iter().any(|x| x == "*");
        item.entry.markets = (!all).then(|| m.clone());
    }
    if let Some(media) = &o.media {
        let mut out = Vec::new();
        for (path, alt) in media {
            let bytes = fsutil::read(path)?;
            check_image(&bytes, MAX_MEDIA_BYTES)
                .map_err(|e| CliError::Usage(format!("image {}: {e}", path.display())))?;
            if alt.trim().is_empty() {
                return Err(CliError::Usage(format!(
                    "image {}: alt text missing (spec §6: required for images)",
                    path.display()
                )));
            }
            out.push(fsip_protocol::item::MediaItem {
                media_type: fsip_protocol::MediaType::Image,
                asset: store_asset(p, &bytes)?,
                poster: None,
                alt: Some(alt.trim().into()),
                caption: None,
            });
        }
        item.media = (!out.is_empty()).then_some(out);
    }
    if let Some(price) = &o.price_gross {
        item.entry.price_hint = match price {
            Some((amount, currency)) => Some(fsip_protocol::catalog::PriceHint::Price(
                fsip_protocol::common::Price {
                    amount: normalize_amount(amount)?,
                    currency: currency.trim().to_ascii_uppercase(),
                    price_type: fsip_protocol::PriceType::Gross,
                    previous_lowest: None,
                    personalised: None,
                },
            )),
            None => None,
        };
    }
    if let Some(offers) = &o.offers {
        item.offers = (!offers.is_empty()).then(|| offers.clone());
    }
    Ok(())
}

/// Largest image file for the icon and product page images.
pub const MAX_MEDIA_BYTES: usize = 4 * 1024 * 1024;
/// Largest image file for the icon.
pub const MAX_ICON_BYTES: usize = 1024 * 1024;

/// Checks an image: PNG, JPEG or WebP (detected by signature), at most `max` bytes.
/// SVG and other formats are not allowed (the client shows only raster images).
pub fn check_image(bytes: &[u8], max: usize) -> std::result::Result<&'static str, String> {
    if bytes.len() > max {
        return Err(format!(
            "{} KiB, at most {} KiB allowed",
            bytes.len() / 1024,
            max / 1024
        ));
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok("jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Ok("webp")
    } else {
        Err("only PNG, JPEG or WebP".into())
    }
}

/// `19,99` → `19.99`; checks the decimal form with at most two decimal places.
pub fn normalize_amount(s: &str) -> Result<String> {
    let t = s.trim().replace(',', ".");
    let ok = !t.is_empty()
        && t.split_once('.').map_or_else(
            || t.bytes().all(|b| b.is_ascii_digit()),
            |(a, b)| {
                !a.is_empty()
                    && a.bytes().all(|c| c.is_ascii_digit())
                    && (1..=2).contains(&b.len())
                    && b.bytes().all(|c| c.is_ascii_digit())
            },
        );
    if !ok {
        return Err(CliError::Usage(format!("price {s:?}: e.g. 19.99")));
    }
    Ok(match t.split_once('.') {
        Some((a, b)) if b.len() == 1 => format!("{a}.{b}0"),
        Some(_) => t,
        None => format!("{t}.00"),
    })
}

/// Attaches an official rating label to the rating `system` (B.6): only PNG up to
/// 512 × 512 pixels and 256 KiB, alt text required, only with source `authority` or
/// `iarc` with a certificate. With the image the operator declares to hold the rights.
fn attach_badge(
    p: &Project,
    item: &mut Item,
    system: &str,
    file: &std::path::Path,
    alts: &[(String, String)],
) -> Result<()> {
    let bytes = fsutil::read(file)?;
    let (width, height) = fsip_protocol::check_badge_png(&bytes)
        .map_err(|e| CliError::Usage(format!("label {}: {e}", file.display())))?;
    let alt = alts
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case(system))
        .map(|(_, a)| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            CliError::Usage(format!(
                "label {system}: alt text missing (--rating-badge-alt {system}=…)"
            ))
        })?;
    let r = item
        .age_ratings
        .iter_mut()
        .flatten()
        .find(|r| r.system.eq_ignore_ascii_case(system))
        .ok_or_else(|| CliError::Usage(format!("no rating {system} (--age-ratings)")))?;
    let allowed = r.source.as_ref().is_some_and(|s| {
        matches!(
            s.method,
            RatingSourceMethod::Authority | RatingSourceMethod::Iarc
        ) && s
            .certificate
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
    });
    if !allowed {
        return Err(CliError::Usage(format!(
            "label {system}: only with source.method authority or iarc with source.certificate"
        )));
    }
    let asset = store_asset(p, &bytes)?;
    let label = r
        .label
        .get_or_insert_with(|| fsip_protocol::item::AgeRatingLabel {
            text: LocalizedText::Plain(format!("{system} {}", r.value.clone().unwrap_or_default())),
            badge: None,
            icon: None,
        });
    label.badge = Some(fsip_protocol::RatingBadge {
        asset,
        width,
        height,
        alt: LocalizedText::Plain(alt),
    });
    label.icon = None;
    Ok(())
}

/// Warnings about ratings: the level does not match the system's table.
pub fn rating_warnings(ratings: &[AgeRating]) -> Vec<String> {
    const KNOWN: &[(&str, &[&str])] = &[
        ("USK", &["0", "6", "12", "16", "18"]),
        ("FSK", &["0", "6", "12", "16", "18"]),
        ("PEGI", &["3", "7", "12", "16", "18"]),
        ("ESRB", &["E", "E10+", "T", "M", "AO", "RP"]),
    ];
    ratings
        .iter()
        .filter_map(|r| {
            let (_, levels) = KNOWN
                .iter()
                .find(|(s, _)| s.eq_ignore_ascii_case(&r.system))?;
            let v = r.value.as_deref()?;
            (!levels.contains(&v)).then(|| {
                format!(
                    "rating {} with unknown level {v} (known: {})",
                    r.system,
                    levels.join(", ")
                )
            })
        })
        .collect()
}

/// Minimum age for the catalog: the value for all other countries (`*`), otherwise none.
fn catalog_min_age(ratings: &[AgeRating]) -> Option<u8> {
    ratings
        .iter()
        .find(|r| {
            r.regions
                .as_ref()
                .is_some_and(|rs| rs.iter().any(|x| x == "*"))
        })
        .and_then(|r| r.min_age)
}

/// Age ratings per spec §10: display text is required, kind known, regions
/// given, self-assessment never legally binding.
fn check_age_ratings(ratings: &[AgeRating]) -> Result<()> {
    for r in ratings {
        let what = &r.system;
        let has_text = r.label.as_ref().is_some_and(|l| match &l.text {
            LocalizedText::Plain(t) => !t.trim().is_empty(),
            LocalizedText::Map(m) => m.values().any(|t| !t.trim().is_empty()),
        });
        if !has_text {
            return Err(CliError::Usage(format!(
                "age rating {what}: label.text missing"
            )));
        }
        if r.rating_type.as_ref().is_none_or(|t| !t.is_known()) {
            return Err(CliError::Usage(format!(
                "age rating {what}: type missing or unknown"
            )));
        }
        if r.regions.as_ref().is_none_or(Vec::is_empty) {
            return Err(CliError::Usage(format!(
                "age rating {what}: regions missing"
            )));
        }
        let self_rated =
            r.source.as_ref().map(|s| &s.method) == Some(&RatingSourceMethod::SelfRated);
        if r.label.as_ref().is_some_and(|l| l.badge.is_some()) && !fsip_protocol::badge_allowed(r) {
            return Err(CliError::Usage(format!(
                "age rating {what}: label.badge only with authority/iarc and certificate, alt text and size up to 512 pixels"
            )));
        }
        if self_rated && r.binding == Some(RatingBinding::Legal) {
            return Err(CliError::Usage(format!(
                "age rating {what}: a self-assessment cannot be legally binding"
            )));
        }
    }
    Ok(())
}

fn check(item: &Item) -> Result<()> {
    if !item.entry.kind.is_known() {
        return Err(CliError::Usage(format!(
            "unknown item kind {} (known: {})",
            item.entry.kind,
            ContentKind::KNOWN.join(", ")
        )));
    }
    if !item.entry.access.is_known() {
        return Err(CliError::Usage(format!(
            "unknown access {} (known: {})",
            item.entry.access,
            ItemAccess::KNOWN.join(", ")
        )));
    }
    if let Some(r) = &item.age_ratings {
        check_age_ratings(r)?;
    }
    fsip_protocol::relations::validate_relations(item)
        .map_err(|e| CliError::Usage(e.to_string()))?;
    if let Some(u) = &item.external_purchase_url {
        if !u.starts_with("https://") {
            return Err(CliError::Usage(
                "--external-purchase-url must start with https://".into(),
            ));
        }
    }
    Ok(())
}

/// Stores bytes content-addressed under `assets/` and returns the hash.
pub fn store_asset(p: &Project, bytes: &[u8]) -> Result<Sha256Hash> {
    let h = Sha256Hash::of(bytes);
    fsutil::write_if_missing(&p.asset_path(&h), bytes)?;
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratings(v: serde_json::Value) -> Vec<AgeRating> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn prices_and_images() {
        assert_eq!(normalize_amount("19,9").unwrap(), "19.90");
        assert_eq!(normalize_amount("5").unwrap(), "5.00");
        assert!(normalize_amount("1.234").is_err());
        assert!(normalize_amount("-1").is_err());
        assert_eq!(check_image(DEFAULT_ICON, MAX_ICON_BYTES), Ok("png"));
        assert!(check_image(b"<svg/>", MAX_ICON_BYTES).is_err());
        assert!(check_image(&[0u8; 2048], 1024).is_err());
    }

    #[test]
    fn markets_and_images_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::Project {
            dir: dir.path().to_path_buf(),
            config: toml::from_str("[server]\nname = \"T\"\norigins = [\"store.example\"]\n")
                .unwrap(),
        };
        let shot = dir.path().join("s.png");
        std::fs::write(&shot, DEFAULT_ICON).unwrap();
        let mut o = AddOptions::for_item(ItemId::new("de.x.app"));
        o.kind = Some("app".into());
        o.name = Some("App".into());
        o.markets = Some(vec!["DE".into(), "EU".into()]);
        o.media = Some(vec![(shot.clone(), "Startbild".into())]);
        o.price_gross = Some(Some(("9,5".into(), "eur".into())));
        assert!(run(&p, &o).unwrap());
        let it: Item = fsutil::read_json(&p.item_path(&o.item)).unwrap();
        assert_eq!(
            it.entry.markets.as_deref(),
            Some(&["DE".to_owned(), "EU".to_owned()][..])
        );
        assert_eq!(it.media.as_ref().map(Vec::len), Some(1));
        let mut o2 = AddOptions::for_item(o.item.clone());
        o2.markets = Some(vec!["*".into()]);
        o2.media = Some(vec![(shot, " ".into())]);
        assert!(run(&p, &o2).is_err(), "alt text missing");
        o2.media = None;
        run(&p, &o2).unwrap();
        let it: Item = fsutil::read_json(&p.item_path(&o.item)).unwrap();
        assert!(it.entry.markets.is_none());
    }

    #[test]
    fn placeholder_icon_is_known_to_protocol() {
        assert!(fsip_protocol::catalog::is_placeholder_icon(
            &Sha256Hash::of(DEFAULT_ICON)
        ));
    }

    #[test]
    fn age_ratings_are_checked() {
        let ok = ratings(serde_json::json!([{
            "system": "x-selbst", "regions": ["*"], "type": "exempt", "min_age": 0,
            "binding": "advisory", "source": {"method": "self"},
            "label": {"text": {"de": "Ohne Altersbeschränkung"}}
        }]));
        check_age_ratings(&ok).unwrap();
        assert_eq!(catalog_min_age(&ok), Some(0));
        let no_label = ratings(serde_json::json!([{
            "system": "x-selbst", "regions": ["*"], "type": "exempt"
        }]));
        assert!(check_age_ratings(&no_label).is_err());
        let legal_self = ratings(serde_json::json!([{
            "system": "x-selbst", "regions": ["*"], "type": "min_age", "min_age": 6,
            "binding": "legal", "source": {"method": "self"}, "label": {"text": "ab 6"}
        }]));
        assert!(check_age_ratings(&legal_self).is_err());
        let no_region = ratings(serde_json::json!([{
            "system": "x-selbst", "type": "exempt", "label": {"text": "x"}
        }]));
        assert!(check_age_ratings(&no_region).is_err());
        let odd = ratings(serde_json::json!([{"system": "USK", "value": "15"}]));
        assert_eq!(rating_warnings(&odd).len(), 1);
    }

    fn png(w: u32, h: u32, extra: usize) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend(vec![0u8; 5 + extra]);
        b
    }

    #[test]
    fn label_image_is_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Project {
            dir: tmp.path().to_owned(),
            config: toml::from_str("[server]\nname = \"x\"\norigins = [\"https://x.example\"]\n")
                .unwrap(),
        };
        let mut item: Item = serde_json::from_value(serde_json::json!({
            "id": "de.x.spiel", "kind": "app", "name": "S", "summary": "s",
            "icon": format!("sha256:{}", "0".repeat(64)), "access": "free",
            "publisher": "P", "developer": "D", "description": [],
            "age_ratings": [
              {"system": "USK", "regions": ["DE"], "type": "min_age", "value": "16", "min_age": 16,
               "source": {"method": "authority", "certificate": "USK-123"},
               "label": {"text": {"de": "USK ab 16 Jahren"}}},
              {"system": "x-selbst", "regions": ["*"], "type": "exempt",
               "source": {"method": "self"}, "label": {"text": "free"}}]
        }))
        .unwrap();
        let write = |name: &str, b: &[u8]| {
            let f = tmp.path().join(name);
            std::fs::write(&f, b).unwrap();
            f
        };
        let alt = vec![(
            "USK".to_owned(),
            "Offizielles Alterskennzeichen: USK ab 16 Jahren".to_owned(),
        )];
        let jpeg = write("a.jpg", b"\xff\xd8\xff\xe0 jpeg");
        assert!(attach_badge(&p, &mut item, "USK", &jpeg, &alt).is_err());
        let big = write("b.png", &png(600, 600, 0));
        assert!(attach_badge(&p, &mut item, "USK", &big, &alt).is_err());
        let heavy = write("c.png", &png(256, 256, 300 * 1024));
        assert!(attach_badge(&p, &mut item, "USK", &heavy, &alt).is_err());
        let ok = write("d.png", &png(256, 256, 0));
        assert!(
            attach_badge(&p, &mut item, "USK", &ok, &[]).is_err(),
            "without alt text"
        );
        assert!(
            attach_badge(
                &p,
                &mut item,
                "x-selbst",
                &ok,
                &[("x-selbst".into(), "a".into())]
            )
            .is_err(),
            "self-assessment"
        );
        attach_badge(&p, &mut item, "USK", &ok, &alt).unwrap();
        check_age_ratings(item.age_ratings.as_ref().unwrap()).unwrap();
        let usk = &item.age_ratings.as_ref().unwrap()[0];
        assert!(fsip_protocol::badge_allowed(usk));
        let b = usk.label.as_ref().unwrap().badge.as_ref().unwrap();
        assert_eq!((b.width, b.height), (256, 256));
        assert!(p.asset_path(&b.asset).exists());
    }
}
