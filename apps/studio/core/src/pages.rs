//! Pages (change 2027-01-K1): Studio's page builder. Reads and writes
//! the own layout (`layout.json`) and the sections of the product pages
//! (`page_blocks` in `items/<id>/item.json`), checks both with the rules from
//! `fsip-protocol` and builds the preview with the same implementation as the client
//! (`fsip-client-core`).

use std::collections::BTreeSet;

use fsip_cli::project::Project;
use fsip_cli::publish::content;
pub use fsip_protocol::page::Issue;
use fsip_protocol::page::{self, Known, PageBlock};
use fsip_protocol::{CatalogPart, EntrySummary, Layout};
use serde::Serialize;
use serde_json::Value;

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// Image from the look for selection.
#[derive(Debug, Clone, Serialize)]
pub struct LookImage {
    /// Key.
    pub key: String,
    /// Alt text from the look (if any).
    pub alt: Option<String>,
}

/// Content for selection lists.
#[derive(Debug, Clone, Serialize)]
pub struct ItemChoice {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Kind.
    pub kind: String,
}

/// State of the page builder.
#[derive(Debug, Clone, Serialize)]
pub struct PagesState {
    /// Store name (header title without its own title).
    pub store_name: String,
    /// Layout (own one or the automatic one from the settings).
    pub layout: Value,
    /// Own layout (`layout.json`) present.
    pub custom: bool,
    /// Content of the project.
    pub items: Vec<ItemChoice>,
    /// Images of the look.
    pub look_images: Vec<LookImage>,
    /// Styles of the look.
    pub styles: Vec<String>,
    /// Tile styles of the look.
    pub tiles: Vec<String>,
    /// Findings.
    pub issues: Vec<Issue>,
}

/// Preview of a layout: tabs as in the client, plus the findings.
#[derive(Debug, Clone, Serialize)]
pub struct PagesPreview {
    /// Tabs (blocks with position `at`).
    pub tabs: Vec<fsip_client_core::dto::TabView>,
    /// Findings.
    pub issues: Vec<Issue>,
}

/// Preview of a product page with findings for its sections.
#[derive(Debug, Clone, Serialize)]
pub struct ItemPagePreview {
    /// Product page as in the client.
    pub view: fsip_client_core::dto::ProductView,
    /// Findings.
    pub issues: Vec<Issue>,
}

/// Imported image.
#[derive(Debug, Clone, Serialize)]
pub struct ImportedImage {
    /// Hash (`sha256:…`).
    pub hash: String,
    /// Preview.
    pub data_url: String,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Notice (e.g. `too_small`), otherwise `None`.
    pub note: Option<String>,
}

/// Sections of a product page.
#[derive(Debug, Clone, Serialize)]
pub struct ItemPage {
    /// `page_blocks` (empty: none).
    pub blocks: Value,
    /// Findings.
    pub issues: Vec<Issue>,
}

fn look_doc(p: &Project) -> Option<Value> {
    fsip_cli::look::source(p).ok().flatten()
}

fn look_images(look: Option<&Value>) -> Vec<LookImage> {
    let Some(assets) = look
        .and_then(|l| l.get("assets"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    assets
        .iter()
        .filter(|(_, v)| v.get("kind").and_then(Value::as_str) == Some("image"))
        .map(|(k, v)| LookImage {
            key: k.clone(),
            alt: v.get("alt").and_then(|a| match a {
                Value::String(s) => Some(s.clone()),
                Value::Object(m) => m
                    .get("en")
                    .or_else(|| m.values().next())
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                _ => None,
            }),
        })
        .collect()
}

fn names_of(look: Option<&Value>, field: &str) -> Vec<String> {
    look.and_then(|l| l.get(field))
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

fn item_ids(p: &Project) -> Result<BTreeSet<String>> {
    Ok(p.item_ids()?.iter().map(ToString::to_string).collect())
}

/// Layout of the project: `layout.json` or the automatic one.
pub fn current_layout(p: &Project) -> Result<(Layout, bool)> {
    let src = content::load_sources(p)?;
    if let Some(l) = src.layout {
        return Ok((l, true));
    }
    let entries: Vec<EntrySummary> = src
        .items
        .iter()
        .map(|i| content::effective_item(i, src.releases.get(&i.entry.id)).entry)
        .collect();
    Ok((
        content::default_layout_with(&entries, &p.config.look),
        false,
    ))
}

fn parse_layout(v: &Value) -> Result<Layout> {
    serde_json::from_value(v.clone()).map_err(|e| invalid(format!("layout: {e}")))
}

fn parse_blocks(v: &Value) -> Result<Vec<PageBlock>> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    serde_json::from_value(v.clone()).map_err(|e| invalid(format!("page_blocks: {e}")))
}

/// Findings of a layout (content and look images of the project).
pub fn layout_issues(p: &Project, l: &Layout) -> Result<Vec<Issue>> {
    let ids = item_ids(p)?;
    let keys = fsip_cli::publish::refs::look_image_keys(&look_doc(p).unwrap_or(Value::Null));
    Ok(page::validate_layout(
        l,
        &Known {
            items: Some(&ids),
            tabs: None,
            look_assets: Some(&keys),
        },
    ))
}

/// Findings of a product page's sections.
pub fn page_issues(p: &Project, blocks: &[PageBlock]) -> Result<Vec<Issue>> {
    let ids = item_ids(p)?;
    let keys = fsip_cli::publish::refs::look_image_keys(&look_doc(p).unwrap_or(Value::Null));
    Ok(page::validate_page_blocks(
        blocks,
        &Known {
            items: Some(&ids),
            tabs: None,
            look_assets: Some(&keys),
        },
    ))
}

/// Findings for the pre-publish checklist: `(code, item, detail)`.
pub fn publish_findings(p: &Project) -> Result<Vec<(&'static str, Option<String>, String)>> {
    let mut out = Vec::new();
    let src = content::load_sources(p)?;
    if let Some(l) = &src.layout {
        for i in layout_issues(p, l)? {
            out.push(("layout_invalid", None, i.to_string()));
        }
    }
    for it in &src.items {
        if let Some(b) = &it.page_blocks {
            for i in page_issues(p, b)? {
                out.push(("page_invalid", Some(it.entry.id.to_string()), i.to_string()));
            }
        }
    }
    Ok(out)
}

/// Catalog entries, header and texts as when publishing (for the preview).
fn catalog_for_preview(
    p: &Project,
    layout: Option<Layout>,
) -> Result<(
    Vec<EntrySummary>,
    Option<CatalogPart>,
    Vec<fsip_protocol::Strings>,
)> {
    let mut src = content::load_sources(p)?;
    src.layout = layout;
    src.look = None;
    let docs = content::build_docs(p, &src)?;
    let mut entries = Vec::new();
    let mut head = None;
    let mut strings = Vec::new();
    let langs = preview_languages(p);
    for d in &docs {
        if d.name.starts_with("catalog/") {
            let part: CatalogPart = serde_json::from_value(d.value.clone())
                .map_err(|e| invalid(format!("catalog: {e}")))?;
            entries.extend(part.entries.clone().unwrap_or_default());
            if part.part == 0 {
                head = Some(part);
            }
        }
    }
    for lang in fsip_client_core::text::table_languages(&langs) {
        let name = fsip_protocol::snapshot::names::strings(&lang);
        if let Some(d) = docs.iter().find(|d| d.name == name) {
            if let Ok(s) = serde_json::from_value(d.value.clone()) {
                strings.push(s);
            }
        }
    }
    Ok((entries, head, strings))
}

fn preview_languages(p: &Project) -> Vec<String> {
    let mut langs = p.config.server.languages.clone();
    if !langs.iter().any(|l| l == "en") {
        langs.insert(0, "en".into());
    }
    langs
}

fn now_or(at: Option<i64>) -> i64 {
    at.unwrap_or_else(|| fsip_protocol::UtcTime::now_system().unix())
}

/// Preview of a layout with the same rules as in the client.
pub fn preview_layout(
    p: &Project,
    l: &Layout,
    at: Option<i64>,
) -> Result<Vec<fsip_client_core::dto::TabView>> {
    let (entries, head, strings) = catalog_for_preview(p, Some(l.clone()))?;
    let sid = p.server_id().map(|s| s.to_string()).unwrap_or_default();
    let langs = preview_languages(p);
    let tabs = fsip_client_core::pages::preview_store(
        l,
        &fsip_client_core::pages::PreviewInput {
            server_id: &sid,
            entries: &entries,
            head: head.as_ref(),
            languages: &langs,
            strings: &strings,
            now: now_or(at),
        },
    );
    Ok(tabs)
}

impl Studio {
    /// State of the page builder.
    pub async fn pages_get(&self) -> Result<PagesState> {
        self.with(|o| {
            let (layout, custom) = current_layout(&o.p)?;
            let look = look_doc(&o.p);
            let mut items = Vec::new();
            for id in o.p.item_ids()? {
                let it: fsip_protocol::Item = fsip_cli::fsutil::read_json(&o.p.item_path(&id))?;
                items.push(ItemChoice {
                    id: id.to_string(),
                    name: it
                        .entry
                        .name
                        .resolve(&["en", "de"])
                        .unwrap_or_default()
                        .to_owned(),
                    kind: it.entry.kind.to_string(),
                });
            }
            Ok(PagesState {
                store_name: o
                    .p
                    .config
                    .server
                    .name
                    .resolve(&["en", "de"])
                    .unwrap_or_default()
                    .to_owned(),
                issues: layout_issues(&o.p, &layout)?,
                layout: serde_json::to_value(&layout).map_err(|e| invalid(e.to_string()))?,
                custom,
                items,
                look_images: look_images(look.as_ref()),
                styles: names_of(look.as_ref(), "styles"),
                tiles: names_of(look.as_ref(), "tiles"),
            })
        })
        .await
    }

    /// Preview of an (unsaved) layout; `at`: time for time windows.
    pub async fn pages_preview(&self, layout: Value, at: Option<i64>) -> Result<PagesPreview> {
        self.with(|o| {
            let l = parse_layout(&layout)?;
            Ok(PagesPreview {
                tabs: preview_layout(&o.p, &l, at)?,
                issues: layout_issues(&o.p, &l)?,
            })
        })
        .await
    }

    /// Saves the layout as `layout.json`; `None` removes it (automatic
    /// layout from the settings). It is saved even with findings; publishing
    /// checks them.
    pub async fn pages_save(&self, layout: Option<Value>) -> Result<Vec<Issue>> {
        self.with(|o| {
            let path = o.p.path("layout.json");
            match layout {
                None => {
                    if path.exists() {
                        std::fs::remove_file(&path)?;
                    }
                    Ok(Vec::new())
                }
                Some(v) => {
                    let l = parse_layout(&v)?;
                    if l.tabs.is_empty() {
                        return Err(invalid("layout: at least one tab").with("field", "tabs"));
                    }
                    fsip_cli::fsutil::write_json_pretty(&path, &l)?;
                    layout_issues(&o.p, &l)
                }
            }
        })
        .await
    }

    /// Sections of a product page.
    pub async fn item_page_get(&self, id: &str) -> Result<ItemPage> {
        self.with(|o| {
            let it = crate::items::read_item(&o.p, id)?;
            let blocks = it.page_blocks.clone().unwrap_or_default();
            Ok(ItemPage {
                issues: page_issues(&o.p, &blocks)?,
                blocks: serde_json::to_value(&blocks).map_err(|e| invalid(e.to_string()))?,
            })
        })
        .await
    }

    /// Saves the sections of a product page (empty: removes `page_blocks`).
    pub async fn item_page_save(&self, id: &str, blocks: Value) -> Result<Vec<Issue>> {
        self.with(|o| {
            let parsed = parse_blocks(&blocks)?;
            let item_id = fsip_cli::project::parse_item_id(id)?;
            let path = o.p.item_path(&item_id);
            let mut it = crate::items::read_item(&o.p, id)?;
            it.page_blocks = (!parsed.is_empty()).then(|| parsed.clone());
            fsip_cli::fsutil::write_json_pretty(&path, &it)?;
            page_issues(&o.p, &parsed)
        })
        .await
    }

    /// Preview of the product page with (unsaved) sections.
    pub async fn item_page_preview(
        &self,
        id: &str,
        blocks: Value,
        country: &str,
    ) -> Result<ItemPagePreview> {
        let (parsed, issues) = self
            .with(|o| {
                let b = parse_blocks(&blocks)?;
                let i = page_issues(&o.p, &b)?;
                Ok((b, i))
            })
            .await?;
        Ok(ItemPagePreview {
            view: self.preview_with(id, country, Some(parsed)).await?,
            issues,
        })
    }

    /// Imports an image (PNG, JPEG, WebP) as a content-addressed file under
    /// `assets/` for pages; returns hash and preview.
    pub async fn page_image_import(&self, path: &str) -> Result<ImportedImage> {
        let check = crate::items::check_image_file(std::path::Path::new(path), "media")?;
        if check.data_url.is_none() {
            return Err(StudioError::new(
                "invalid",
                check.problem.clone().unwrap_or_else(|| "format".into()),
            ));
        }
        let bytes = std::fs::read(path)?;
        let hash = self
            .with(|o| Ok(fsip_cli::commands::add::store_asset(&o.p, &bytes)?))
            .await?;
        Ok(ImportedImage {
            hash: hash.to_string(),
            data_url: check.data_url.unwrap_or_default(),
            width: check.width,
            height: check.height,
            note: check.problem,
        })
    }
}
