//! Content: list, form (product page), saving via `fsip add`, image checks
//! and the product page preview exactly as in the client (`fsip-client-core`).

use std::path::{Path, PathBuf};

use base64::Engine;
use fsip_cli::commands::add::{self, AddOptions, MAX_ICON_BYTES, MAX_MEDIA_BYTES};
use fsip_cli::project::{Project, parse_item_id};
use fsip_protocol::{AgeRating, Item, KnownBlock, OpenTagged, ReleaseList, Sha256Hash};
use serde::{Deserialize, Serialize};

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// Row of the content list.
#[derive(Debug, Clone, Serialize)]
pub struct ItemRow {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: String,
    /// Access.
    pub access: String,
    /// Icon (Hash).
    pub icon: String,
    /// Number of releases.
    pub releases: usize,
    /// Newest version.
    pub latest: Option<String>,
    /// Platforms.
    pub platforms: Vec<String>,
    /// Age rating present.
    pub rated: bool,
    /// Markets (empty = everywhere).
    pub markets: Vec<String>,
    /// Draft, published or changed locally.
    pub state: crate::drafts::DraftState,
    /// Icon missing (placeholder).
    pub no_icon: bool,
}

/// Image of the product page.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaForm {
    /// Existing image (hash).
    pub asset: Option<String>,
    /// New file.
    pub path: Option<String>,
    /// Alt text (required).
    pub alt: String,
}

/// Official rating label image.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BadgeForm {
    /// Existing image (hash).
    pub asset: Option<String>,
    /// New file (PNG ≤ 512 × 512, ≤ 256 KiB).
    pub path: Option<String>,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Alt text (required, names system and level).
    pub alt: String,
}

/// Age rating.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RatingForm {
    /// System (USK, PEGI, …, `x-…` for custom ones).
    pub system: String,
    /// Regions (`DE`, `EU`, `*`).
    pub regions: Vec<String>,
    /// Art (`min_age`, `exempt`, `pending`, …).
    pub kind: String,
    /// Level as in the system (`12`, `M`).
    pub value: String,
    /// Minimum age.
    pub min_age: Option<u8>,
    /// Source: `self`, `authority`, `iarc`.
    pub source: String,
    /// Certificate (with `authority`/`iarc`).
    pub certificate: String,
    /// Descriptors (e.g. `usk:violence`).
    pub descriptors: Vec<String>,
    /// Features (e.g. `in_app_purchases`).
    pub interactive: Vec<String>,
    /// Rating text.
    pub label: String,
    /// Label image.
    pub badge: Option<BadgeForm>,
}

/// Form of a content item.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemForm {
    /// ID (Reverse-DNS).
    pub id: String,
    /// Create new.
    pub new: bool,
    /// Art (`app`, `document`, …).
    pub kind: String,
    /// Name.
    pub name: String,
    /// Short text (empty: first paragraph of the description).
    pub summary: String,
    /// Description (Markdown).
    pub description: String,
    /// Publisher.
    pub publisher: String,
    /// Developer.
    pub developer: String,
    /// Categories.
    pub categories: Vec<String>,
    /// Tags.
    pub tags: Vec<String>,
    /// Access (`free`, `login`, `entitlement`, `purchase`).
    pub access: String,
    /// External purchase page (`https://`).
    pub external_purchase_url: String,
    /// Markets (empty = everywhere).
    pub markets: Vec<String>,
    /// Gross price (empty = none).
    pub price: String,
    /// Currency.
    pub currency: String,
    /// Icon (Hash).
    pub icon: Option<String>,
    /// New icon (file).
    pub icon_path: Option<String>,
    /// Images.
    pub media: Vec<MediaForm>,
    /// Age ratings.
    pub ratings: Vec<RatingForm>,
    /// "Belongs to": empty, `addon` (`extends`) or `extra` (`companion_of`).
    pub belongs_to: String,
    /// Content it belongs to (base or main content).
    pub belongs_to_item: String,
    /// Folder in the base's install folder (add-on only; empty = item ID).
    pub target_dir: String,
    /// Related content ("More from this store").
    pub related: Vec<String>,
    /// Contained content (kind `collection`).
    pub contains: Vec<String>,
    /// Add-ons that this content names (output only; Studio maintains them itself).
    #[serde(skip_deserializing)]
    pub addons: Vec<String>,
}

/// Result of the image check.
#[derive(Debug, Clone, Serialize)]
pub struct ImageCheck {
    /// Preview (`data:` URL) – only if the image is valid.
    pub data_url: Option<String>,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Bytes.
    pub bytes: u64,
    /// Problem (code for the text), otherwise `None`.
    pub problem: Option<String>,
}

/// Width and height from a PNG, JPEG or WebP header.
pub fn dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if b.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xff {
                return None;
            }
            let m = b[i + 1];
            let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
            if matches!(m, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                let h = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
                let w = u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]]));
                return Some((w, h));
            }
            i += 2 + len;
        }
        return None;
    }
    if b.len() > 30 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let le24 =
            |i: usize| u32::from(b[i]) | u32::from(b[i + 1]) << 8 | u32::from(b[i + 2]) << 16;
        return match &b[12..16] {
            b"VP8X" => Some((le24(24) + 1, le24(27) + 1)),
            b"VP8 " => Some((
                u32::from(u16::from_le_bytes([b[26], b[27]]) & 0x3fff),
                u32::from(u16::from_le_bytes([b[28], b[29]]) & 0x3fff),
            )),
            b"VP8L" => {
                let v = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
                Some(((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1))
            }
            _ => None,
        };
    }
    None
}

/// `data:` URL of a raster image.
pub fn data_url(bytes: &[u8]) -> Option<String> {
    let mime = match add::check_image(bytes, usize::MAX).ok()? {
        "png" => "image/png",
        "jpeg" => "image/jpeg",
        _ => "image/webp",
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Checks an image for `kind` (`icon`, `media`, `badge`).
pub fn check_image_file(path: &Path, kind: &str) -> Result<ImageCheck> {
    let bytes = std::fs::read(path)?;
    let (w, h) = dimensions(&bytes).unwrap_or((0, 0));
    let problem = match kind {
        "badge" => fsip_protocol::check_badge_png(&bytes)
            .err()
            .map(|_| "badge".to_owned()),
        "icon" => match add::check_image(&bytes, MAX_ICON_BYTES) {
            Err(_) if bytes.len() > MAX_ICON_BYTES => Some("too_large".into()),
            Err(_) => Some("format".into()),
            Ok(_) if w != h => Some("not_square".into()),
            Ok(_) if w < 128 => Some("too_small".into()),
            Ok(_) => None,
        },
        _ => match add::check_image(&bytes, MAX_MEDIA_BYTES) {
            Err(_) if bytes.len() > MAX_MEDIA_BYTES => Some("too_large".into()),
            Err(_) => Some("format".into()),
            Ok(_) if w < 320 => Some("too_small".into()),
            Ok(_) => None,
        },
    };
    let blocking = problem
        .as_deref()
        .is_some_and(|p| matches!(p, "format" | "too_large" | "badge"));
    Ok(ImageCheck {
        data_url: (!blocking).then(|| data_url(&bytes)).flatten(),
        width: w,
        height: h,
        bytes: bytes.len() as u64,
        problem,
    })
}

fn text_of(t: &fsip_protocol::LocalizedText) -> String {
    t.resolve(&["en", "de"]).unwrap_or_default().to_owned()
}

/// Description blocks back to Markdown (for projects from `fsip add`).
pub fn blocks_to_markdown(item: &Item) -> String {
    blocks_markdown(&item.description)
}

/// Blocks back to Markdown (descriptions, posts).
pub fn blocks_markdown(blocks: &fsip_protocol::blocks::Blocks) -> String {
    let mut out = Vec::new();
    for b in blocks {
        let OpenTagged::Known(b) = b else { continue };
        let s = match b {
            KnownBlock::Heading { text, .. } => format!("## {}", text_of(text)),
            KnownBlock::Paragraph { text } => text_of(text),
            KnownBlock::Notice { text, .. } => format!("> {}", text_of(text)),
            KnownBlock::Code { code, .. } => format!("```\n{code}\n```"),
            KnownBlock::List { items, ordered } => items
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    if ordered.unwrap_or(false) {
                        format!("{}. {}", i + 1, text_of(t))
                    } else {
                        format!("- {}", text_of(t))
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => continue,
        };
        out.push(s);
    }
    out.join("\n\n")
}

fn rating_form(r: &AgeRating) -> RatingForm {
    let v = serde_json::to_value(r).unwrap_or_default();
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let list = |k: &str| {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let label = &v["label"]["text"];
    let badge = &v["label"]["badge"];
    RatingForm {
        system: s("system"),
        regions: list("regions"),
        kind: s("type"),
        value: s("value"),
        min_age: v["min_age"].as_u64().and_then(|x| u8::try_from(x).ok()),
        source: v["source"]["method"].as_str().unwrap_or("self").to_owned(),
        certificate: v["source"]["certificate"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        descriptors: list("descriptors"),
        interactive: list("interactive_elements"),
        label: label
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                label
                    .as_object()
                    .and_then(|o| o.values().next())
                    .and_then(|x| x.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default(),
        badge: badge.is_object().then(|| BadgeForm {
            asset: badge["asset"].as_str().map(str::to_owned),
            path: None,
            width: badge["width"].as_u64().unwrap_or(0) as u32,
            height: badge["height"].as_u64().unwrap_or(0) as u32,
            alt: badge["alt"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    badge["alt"]
                        .as_object()
                        .and_then(|o| o.values().next())
                        .and_then(|x| x.as_str())
                        .map(str::to_owned)
                })
                .unwrap_or_default(),
        }),
    }
}

fn rating_value(p: &Project, f: &RatingForm) -> Result<AgeRating> {
    if f.system.trim().is_empty() || f.label.trim().is_empty() || f.regions.is_empty() {
        return Err(
            invalid("age rating: system, regions and label are required").with("field", "ratings"),
        );
    }
    let official = matches!(f.source.as_str(), "authority" | "iarc");
    let mut source =
        serde_json::json!({"method": if f.source.is_empty() { "self" } else { &f.source }});
    if official && !f.certificate.trim().is_empty() {
        source["certificate"] = f.certificate.trim().into();
    }
    let mut label = serde_json::json!({"text": f.label.trim()});
    if let Some(b) = &f.badge {
        let (asset, w, h) = match (&b.path, &b.asset) {
            (Some(path), _) => {
                let bytes = std::fs::read(path)?;
                let (w, h) = fsip_protocol::check_badge_png(&bytes)
                    .map_err(|e| invalid(format!("badge: {e}")).with("field", "badge"))?;
                (add::store_asset(p, &bytes)?.to_string(), w, h)
            }
            (None, Some(a)) => (a.clone(), b.width, b.height),
            (None, None) => (String::new(), 0, 0),
        };
        if !asset.is_empty() {
            if !official || f.certificate.trim().is_empty() {
                return Err(invalid(
                    "official badge only with source authority/iarc and certificate",
                )
                .with("field", "badge"));
            }
            if b.alt.trim().is_empty() {
                return Err(invalid("badge needs alt text").with("field", "badge"));
            }
            label["badge"] =
                serde_json::json!({"asset": asset, "width": w, "height": h, "alt": b.alt.trim()});
        }
    }
    let v = serde_json::json!({
        "system": f.system.trim(),
        "regions": f.regions,
        "type": if f.kind.is_empty() { "min_age" } else { &f.kind },
        "value": (!f.value.trim().is_empty()).then(|| f.value.trim()),
        "min_age": f.min_age,
        "binding": if official { "legal" } else { "advisory" },
        "descriptors": (!f.descriptors.is_empty()).then_some(&f.descriptors),
        "interactive_elements": (!f.interactive.is_empty()).then_some(&f.interactive),
        "source": source,
        "label": label,
    });
    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))
}

fn form_of(p: &Project, item: &Item) -> ItemForm {
    let e = &item.entry;
    let md_path = p.item_dir(&e.id).join("description.md");
    let description =
        std::fs::read_to_string(&md_path).unwrap_or_else(|_| blocks_to_markdown(item));
    let (price, currency) = match &e.price_hint {
        Some(fsip_protocol::catalog::PriceHint::Price(pr)) => {
            (pr.amount.clone(), pr.currency.clone())
        }
        _ => (String::new(), "EUR".into()),
    };
    ItemForm {
        id: e.id.to_string(),
        new: false,
        kind: e.kind.to_string(),
        name: text_of(&e.name),
        summary: text_of(&e.summary),
        description,
        publisher: item.publisher.clone(),
        developer: item.developer.clone(),
        categories: e.categories.clone().unwrap_or_default(),
        tags: e.tags.iter().flatten().map(text_of).collect(),
        access: e.access.to_string(),
        external_purchase_url: item.external_purchase_url.clone().unwrap_or_default(),
        markets: e.markets.clone().unwrap_or_default(),
        price,
        currency,
        icon: (!fsip_protocol::catalog::is_placeholder_icon(&e.icon)).then(|| e.icon.to_string()),
        icon_path: None,
        media: item
            .media
            .iter()
            .flatten()
            .map(|m| MediaForm {
                asset: Some(m.asset.to_string()),
                path: None,
                alt: m.alt.as_ref().map(text_of).unwrap_or_default(),
            })
            .collect(),
        ratings: item
            .all_age_ratings()
            .iter()
            .map(|r| rating_form(r))
            .collect(),
        belongs_to: if rel_first(item, |r| r.extends.as_ref()).is_some() {
            "addon".into()
        } else if rel_first(item, |r| r.companion_of.as_ref()).is_some() {
            "extra".into()
        } else {
            String::new()
        },
        belongs_to_item: rel_first(item, |r| r.extends.as_ref())
            .or_else(|| rel_first(item, |r| r.companion_of.as_ref()))
            .unwrap_or_default(),
        target_dir: item.target_dir.clone().unwrap_or_default(),
        related: ids_of(item.relations.as_ref().and_then(|r| r.related.as_ref())),
        contains: ids_of(item.contains.as_ref()),
        addons: ids_of(item.relations.as_ref().and_then(|r| r.addons.as_ref())),
    }
}

fn rel_first(
    item: &Item,
    f: impl Fn(&fsip_protocol::item::Relations) -> Option<&Vec<fsip_protocol::ItemId>>,
) -> Option<String> {
    item.relations
        .as_ref()
        .and_then(f)
        .and_then(|v| v.first())
        .map(ToString::to_string)
}

fn ids_of(v: Option<&Vec<fsip_protocol::ItemId>>) -> Vec<String> {
    v.into_iter().flatten().map(ToString::to_string).collect()
}

fn id_list(v: &[String]) -> Result<Vec<fsip_protocol::ItemId>> {
    v.iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| parse_item_id(s).map_err(StudioError::from))
        .collect()
}

pub(crate) fn read_item(p: &Project, id: &str) -> Result<Item> {
    let id = parse_item_id(id)?;
    fsip_cli::fsutil::read_json_opt(&p.item_path(&id))?
        .ok_or_else(|| StudioError::new("not_found", "item not found").with("item", id.to_string()))
}

fn asset_path(p: &Project, hash: &str) -> Result<PathBuf> {
    let h: Sha256Hash = hash.parse().map_err(|_| invalid("hash"))?;
    Ok(p.asset_path(&h))
}

/// Saves a form (new or changed) via `fsip add`.
pub fn save(p: &Project, f: &ItemForm) -> Result<ItemForm> {
    let id = parse_item_id(f.id.trim()).map_err(|e| StudioError::from(e).with("field", "id"))?;
    let exists = p.item_path(&id).exists();
    if f.new && exists {
        return Err(StudioError::new("exists", "an item with this ID exists").with("field", "id"));
    }
    if f.new {
        fsip_cli::project::check_new_item_id(&id)
            .map_err(|e| StudioError::from(e).with("field", "id"))?;
    }
    if f.name.trim().is_empty() {
        return Err(invalid("name missing").with("field", "name"));
    }
    let markets = f
        .markets
        .iter()
        .map(|m| m.trim().to_ascii_uppercase())
        .filter(|m| !m.is_empty())
        .collect::<Vec<_>>();
    if markets
        .iter()
        .any(|m| !fsip_protocol::markets::is_valid_entry(m))
    {
        return Err(invalid("markets: country codes, EU or *").with("field", "markets"));
    }
    let dir = p.item_dir(&id);
    std::fs::create_dir_all(&dir)?;
    let md = dir.join("description.md");
    let description = if f.description.trim().is_empty() {
        None
    } else {
        fsip_cli::fsutil::write_atomic(&md, f.description.as_bytes())?;
        Some(md.clone())
    };
    let mut o = AddOptions::for_item(id.clone());
    o.kind = Some(if f.kind.is_empty() {
        "app".into()
    } else {
        f.kind.clone()
    });
    o.name = Some(f.name.trim().to_owned());
    o.summary = (!f.summary.trim().is_empty()).then(|| f.summary.trim().to_owned());
    o.description = description;
    o.access = Some(if f.access.is_empty() {
        "free".into()
    } else {
        f.access.clone()
    });
    o.publisher = (!f.publisher.trim().is_empty()).then(|| f.publisher.trim().to_owned());
    o.developer = (!f.developer.trim().is_empty()).then(|| f.developer.trim().to_owned());
    o.categories = f
        .categories
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    o.tags = f
        .tags
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    o.external_purchase_url = (!f.external_purchase_url.trim().is_empty())
        .then(|| f.external_purchase_url.trim().to_owned());
    o.markets = Some(markets);
    o.price_gross = Some(if f.price.trim().is_empty() {
        None
    } else {
        Some((
            f.price.trim().to_owned(),
            if f.currency.trim().is_empty() {
                "EUR".into()
            } else {
                f.currency.trim().to_ascii_uppercase()
            },
        ))
    });
    o.icon = match (&f.icon_path, &f.icon) {
        (Some(path), _) => Some(PathBuf::from(path)),
        (None, Some(h)) => Some(asset_path(p, h)?),
        (None, None) => None,
    };
    let mut media = Vec::new();
    for m in &f.media {
        let path = match (&m.path, &m.asset) {
            (Some(path), _) => PathBuf::from(path),
            (None, Some(h)) => asset_path(p, h)?,
            (None, None) => continue,
        };
        media.push((path, m.alt.clone()));
    }
    o.media = Some(media);
    o.age_ratings_value = Some(
        f.ratings
            .iter()
            .map(|r| rating_value(p, r))
            .collect::<Result<Vec<_>>>()?,
    );
    let target = f.belongs_to_item.trim();
    let base = (!target.is_empty())
        .then(|| parse_item_id(target))
        .transpose()
        .map_err(|e| StudioError::from(e).with("field", "belongs_to_item"))?;
    if base.is_some() && f.belongs_to.is_empty() {
        return Err(invalid("belongs to: add-on or extra").with("field", "belongs_to"));
    }
    if let Some(b) = &base {
        if !p.item_path(b).exists() || b == &id {
            return Err(invalid("belongs to: unknown item").with("field", "belongs_to_item"));
        }
    }
    o.relations = add::RelationEdit {
        extends: Some(base.clone().filter(|_| f.belongs_to == "addon")),
        target_dir: Some(
            (f.belongs_to == "addon" && !f.target_dir.trim().is_empty())
                .then(|| f.target_dir.trim().to_owned()),
        ),
        companion_of: Some(
            base.filter(|_| f.belongs_to == "extra")
                .into_iter()
                .collect(),
        ),
        related: Some(id_list(&f.related).map_err(|e| e.with("field", "related"))?),
        contains: Some(id_list(&f.contains).map_err(|e| e.with("field", "contains"))?),
    };
    add::run(p, &o).map_err(|e| StudioError::from(e).with("field", "belongs_to"))?;
    let item: Item = fsip_cli::fsutil::read_json(&p.item_path(&id))?;
    Ok(form_of(p, &item))
}

/// List of all content.
pub fn list(p: &Project) -> Result<Vec<ItemRow>> {
    let mut out = Vec::new();
    let record = crate::drafts::load(p)?;
    let states = crate::drafts::item_states(p, &record)?;
    for id in p.item_ids()? {
        let item: Item = fsip_cli::fsutil::read_json(&p.item_path(&id))?;
        let rel: Option<ReleaseList> = fsip_cli::fsutil::read_json_opt(&p.releases_path(&id))?;
        let eff = fsip_cli::publish::content::effective_item(&item, rel.as_ref());
        let latest = rel
            .as_ref()
            .and_then(|l| {
                l.releases
                    .iter()
                    .filter(|r| !l.is_revoked(r.seq))
                    .max_by_key(|r| r.seq)
            })
            .map(|r| r.version.clone());
        out.push(ItemRow {
            id: id.to_string(),
            name: text_of(&item.entry.name),
            kind: item.entry.kind.to_string(),
            access: item.entry.access.to_string(),
            icon: item.entry.icon.to_string(),
            releases: rel.as_ref().map_or(0, |l| l.releases.len()),
            latest,
            platforms: eff
                .entry
                .platforms
                .iter()
                .flatten()
                .map(|p| format!("{}/{}", p.os, p.arch))
                .collect(),
            rated: !item.all_age_ratings().is_empty(),
            markets: item.entry.markets.clone().unwrap_or_default(),
            state: states
                .get(id.as_str())
                .copied()
                .unwrap_or(crate::drafts::DraftState::Draft),
            no_icon: fsip_protocol::catalog::is_placeholder_icon(&item.entry.icon),
        });
    }
    Ok(out)
}

impl Studio {
    /// Content list.
    pub async fn items(&self) -> Result<Vec<ItemRow>> {
        self.with(|o| list(&o.p)).await
    }

    /// Form of a content item.
    pub async fn item(&self, id: &str) -> Result<ItemForm> {
        self.with(|o| Ok(form_of(&o.p, &read_item(&o.p, id)?)))
            .await
    }

    /// Save the form.
    pub async fn save_item(&self, f: ItemForm) -> Result<ItemForm> {
        self.with(|o| save(&o.p, &f)).await
    }

    /// Delete content (unpublished draft only; published files stay
    /// available until their snapshot expires).
    pub async fn delete_item(&self, id: &str) -> Result<()> {
        self.with(|o| {
            let id = parse_item_id(id)?;
            let dir = o.p.item_dir(&id);
            if dir.exists() {
                std::fs::remove_dir_all(dir)?;
            }
            Ok(())
        })
        .await
    }

    /// Image from the project as a `data:` URL.
    pub async fn asset(&self, hash: &str) -> Result<String> {
        self.with(|o| {
            let bytes = std::fs::read(asset_path(&o.p, hash)?)?;
            data_url(&bytes).ok_or_else(|| invalid("not a raster image"))
        })
        .await
    }

    /// Product page preview as in the client (for `country`).
    pub async fn preview(
        &self,
        id: &str,
        country: &str,
    ) -> Result<fsip_client_core::dto::ProductView> {
        self.preview_with(id, country, None).await
    }

    /// Preview with different sections (`page_blocks`, page builder).
    pub async fn preview_with(
        &self,
        id: &str,
        country: &str,
        page_blocks: Option<Vec<fsip_protocol::page::PageBlock>>,
    ) -> Result<fsip_client_core::dto::ProductView> {
        self.with(|o| {
            let mut item = read_item(&o.p, id)?;
            if let Some(b) = page_blocks {
                item.page_blocks = Some(b);
            }
            let rel: Option<ReleaseList> =
                fsip_cli::fsutil::read_json_opt(&o.p.releases_path(&item.entry.id))?;
            let eff = fsip_cli::publish::content::effective_item(&item, rel.as_ref());
            let mut entries = Vec::new();
            for other in o.p.item_ids()? {
                if let Some(x) = fsip_cli::fsutil::read_json_opt::<Item>(&o.p.item_path(&other))? {
                    entries.push(x.entry);
                }
            }
            let sid = o.p.server_id()?;
            let legal = crate::project::legal_of(&o.p);
            let markets: Option<fsip_protocol::markets::MarketsBlock> =
                fsip_cli::fsutil::read_json_opt(&o.p.markets_path())?;
            let langs = vec!["en".to_owned()];
            // Preview country: the one picked, else the store's seat, else none in particular (US).
            let seat = legal.country.clone().unwrap_or_default();
            let country = if fsip_protocol::markets::is_country(country) {
                country
            } else if fsip_protocol::markets::is_country(&seat) {
                seat.as_str()
            } else {
                "US"
            };
            Ok(fsip_client_core::product::preview(
                &fsip_client_core::product::PreviewInput {
                    server_id: &sid,
                    entries: &entries,
                    page: &eff,
                    releases: rel.as_ref(),
                    languages: &langs,
                    country,
                    accent: o.p.config.look.accent.as_deref(),
                    legal: Some(&legal),
                    reports: false,
                    commerce: o
                        .p
                        .config
                        .dynamic
                        .as_ref()
                        .is_some_and(|d| d.profiles.contains_key("commerce")),
                    markets: markets.as_ref(),
                },
            ))
        })
        .await
    }
}

/// Result of checking a new item ID (while typing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdCheck {
    /// The checked input (trimmed).
    pub id: String,
    /// `ok`, `empty`, `format`, `exists` (already in the project) or `published` (already
    /// published on the server, no longer present locally).
    pub status: &'static str,
    /// Suggestion from the store domain (reversed) and name, e.g. `example.lantern.snake`.
    pub suggestion: String,
}

/// Part of an ID from a name: lowercase letters, digits, hyphens.
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            'ß' => 's',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// Suggestion: store domain reversed (without port and without a leading `store.`/`www.`)
/// plus name: `store.lantern.example` + "Snake" → `example.lantern.snake`.
pub fn suggest_id(origin: &str, name: &str) -> String {
    let host = origin
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut labels: Vec<&str> = host.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() > 2 && matches!(labels[0], "store" | "www" | "shop" | "fsip") {
        labels.remove(0);
    }
    let all_ip = labels.iter().all(|l| l.chars().all(|c| c.is_ascii_digit()));
    let mut parts: Vec<String> = if all_ip || labels.is_empty() {
        vec!["com".into(), "example".into()]
    } else {
        labels.iter().rev().map(|l| slug(l)).collect()
    };
    let n = slug(name);
    parts.push(if n.is_empty() { "app".into() } else { n });
    parts.join(".")
}

/// Checks a new item ID against format, project and the published state.
pub fn check_id(p: &Project, id: &str, name: &str) -> Result<IdCheck> {
    let id = id.trim();
    let origin = p.config.server.origins.first().cloned().unwrap_or_default();
    let suggestion = suggest_id(&origin, name);
    let status = if id.is_empty() {
        "empty"
    } else {
        match parse_item_id(id) {
            Err(_) => "format",
            Ok(iid) if fsip_cli::project::check_new_item_id(&iid).is_err() => "reserved",
            Ok(iid) if p.item_path(&iid).exists() => "exists",
            Ok(_) => {
                let rec = crate::drafts::load(p)?;
                let state = fsip_cli::publish::load_state(p)?;
                if rec.items.contains_key(id) || state.targets.contains_key(&format!("items/{id}"))
                {
                    "published"
                } else {
                    "ok"
                }
            }
        }
    };
    Ok(IdCheck {
        id: id.to_owned(),
        status,
        suggestion,
    })
}

impl Studio {
    /// Checks a new item ID while typing.
    pub async fn check_item_id(&self, id: &str, name: &str) -> Result<IdCheck> {
        self.with(|o| check_id(&o.p, id, name)).await
    }
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn suggestions() {
        assert_eq!(
            suggest_id("store.lantern.example", "Snake"),
            "example.lantern.snake"
        );
        assert_eq!(
            suggest_id("lantern.example:8443", "FSIP Snake!"),
            "example.lantern.fsip-snake"
        );
        assert_eq!(suggest_id("127.0.0.1:4000", "Größe"), "com.example.grose");
        assert!(parse_item_id(&suggest_id("Store.Example.DE", "My Game 2")).is_ok());
    }
}
