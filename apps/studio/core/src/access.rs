//! Store → Access (change 2027-01-J2, `spaces@1` and `realms@1`): create areas,
//! assign content (public, signed-in accounts only, area), create and revoke
//! passphrase links, rotate keys, leak check before publishing.
//!
//! Link and passphrase leave the core exactly once (the "New link" response); the
//! project stores only the encrypted secrets (key storage).

use fsip_cli::access::{self, AccessFile, Tier};
use fsip_protocol::{ItemId, UtcTime};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::Studio;
use crate::error::{Result, StudioError, invalid};

/// A link in the list (without the secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkRow {
    /// Location key (reveals nothing about the secret).
    pub locator: String,
    /// Label.
    pub label: String,
    /// Created (RFC 3339).
    pub created: String,
    /// Valid until.
    pub not_after: Option<String>,
    /// Mit Passphrase.
    pub passphrase: bool,
    /// Revoked.
    pub revoked: bool,
}

/// An area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpaceRow {
    /// Name (a–z, 0–9, -).
    pub name: String,
    /// Area ID (`s-…`).
    pub id: String,
    /// Title in the client.
    pub title: String,
    /// `static` or `server`.
    pub tier: String,
    /// Current epoch.
    pub epoch: u32,
    /// Assigned content.
    pub items: Vec<String>,
    /// Links.
    pub links: Vec<LinkRow>,
    /// Links revoked since the last key rotation (rotation recommended).
    pub rotation_due: bool,
}

/// A content item with its location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaceRow {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// `public`, `members` or area name.
    pub place: String,
}

/// State of "Access".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccessView {
    /// The project has a server (tier "Server" and `members` possible).
    pub has_server: bool,
    /// Areas.
    pub spaces: Vec<SpaceRow>,
    /// All content with location.
    pub items: Vec<PlaceRow>,
    /// Minimum length of custom passphrases.
    pub passphrase_min_chars: usize,
}

/// New link: visible only in this response.
#[derive(Debug, Clone, Serialize)]
pub struct NewLinkView {
    /// Der Link (`fsip://…/unlock?…#…`).
    pub link: String,
    /// The passphrase (share separately), if any.
    pub passphrase: Option<String>,
    /// Location key.
    pub locator: String,
}

/// Input for "New link".
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LinkForm {
    /// Area.
    pub space: String,
    /// Label (e.g. "Patreon tier 2").
    #[serde(default)]
    pub label: String,
    /// `generate` (default), `own` or `none`.
    #[serde(default)]
    pub passphrase_mode: String,
    /// Custom passphrase (only with `own`).
    #[serde(default)]
    pub passphrase: String,
    /// Valid for days (0 = no expiry).
    #[serde(default)]
    pub days: u32,
}

/// Result of the leak check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeakRow {
    /// Public file.
    pub file: String,
    /// What it reveals (ID, name, `image`).
    pub what: String,
    /// Affected content.
    pub item: String,
}

/// Leak check (without publishing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeakCheck {
    /// No traces found.
    pub ok: bool,
    /// Traces found.
    pub leaks: Vec<LeakRow>,
    /// Check not possible (e.g. no server reachable), error text.
    pub error: Option<String>,
}

fn tier_name(t: Tier) -> &'static str {
    match t {
        Tier::Static => "static",
        Tier::Server => "server",
    }
}

fn view_of(p: &fsip_cli::project::Project, linked: bool) -> Result<AccessView> {
    let f = AccessFile::load(p)?;
    let mut items = Vec::new();
    for id in p.item_ids().unwrap_or_default() {
        let Ok(it) = fsip_cli::fsutil::read_json::<fsip_protocol::Item>(&p.item_path(&id)) else {
            continue;
        };
        // `placement` names the area ID; the UI works with names.
        let place = match f.placement(&id) {
            None => "public".to_owned(),
            Some(x) => f
                .spaces
                .iter()
                .find(|s| s.id == x)
                .map_or_else(|| x.to_owned(), |s| s.name.clone()),
        };
        items.push(PlaceRow {
            id: id.to_string(),
            name: it
                .entry
                .name
                .resolve(&["en", "de"])
                .unwrap_or_default()
                .to_owned(),
            place,
        });
    }
    Ok(AccessView {
        has_server: linked || p.config.dynamic.is_some(),
        spaces: f
            .spaces
            .iter()
            .map(|s| SpaceRow {
                name: s.name.clone(),
                id: s.id.clone(),
                title: s.title.clone(),
                tier: tier_name(s.tier).to_owned(),
                epoch: s.epoch,
                items: s.items.iter().map(ToString::to_string).collect(),
                links: s
                    .links
                    .iter()
                    .map(|l| LinkRow {
                        locator: l.locator.clone(),
                        label: l.label.clone(),
                        created: l.created.to_string(),
                        not_after: l.not_after.map(|t| t.to_string()),
                        passphrase: l.passphrase,
                        revoked: l.revoked,
                    })
                    .collect(),
                rotation_due: s.ended_since_epoch > 0,
            })
            .collect(),
        items,
        passphrase_min_chars: fsip_protocol::spaces::PASSPHRASE_MIN_CHARS,
    })
}

/// Parses "leak: <file> names <what> (<item>)" from the publish output.
pub fn parse_leaks(lines: &[String]) -> Vec<LeakRow> {
    lines
        .iter()
        .filter_map(|l| {
            let rest = l
                .trim_start()
                .trim_start_matches("- ")
                .strip_prefix("leak: ")?;
            let (file, rest) = rest.split_once(" names ")?;
            let (what, item) = rest.rsplit_once(" (")?;
            Some(LeakRow {
                file: file.to_owned(),
                what: what.to_owned(),
                item: item.trim_end_matches(')').to_owned(),
            })
        })
        .collect()
}

fn cli_err(e: fsip_cli::error::CliError) -> StudioError {
    StudioError::from(e)
}

impl Studio {
    /// Store → Access.
    pub async fn access(&self) -> Result<AccessView> {
        self.with(|o| view_of(&o.p, o.meta.server.is_some())).await
    }

    /// New area. `static` needs only web space (weaker), `server` needs a server.
    pub async fn access_create(&self, name: &str, title: &str, tier: &str) -> Result<AccessView> {
        self.with(|o| {
            let linked = o.meta.server.is_some();
            let tier = match tier {
                "static" => Tier::Static,
                "server" if linked || o.p.config.dynamic.is_some() => Tier::Server,
                "server" => {
                    return Err(StudioError::new(
                        "needs_server",
                        "the server tier needs a paired FSIP server",
                    ));
                }
                o => return Err(invalid(format!("tier {o}")).with("field", "tier")),
            };
            let title = fsip_protocol::user_text::sanitize_line(title, 80);
            if title.trim().is_empty() {
                return Err(invalid("title").with("field", "title"));
            }
            access::create(&o.p, name, &title, tier, &mut o.pw())
                .map_err(|e| cli_err(e).with("field", "name"))?;
            view_of(&o.p, linked)
        })
        .await
    }

    /// Location of a content item: `public`, `members` or area name.
    pub async fn access_place(&self, item: &str, to: &str) -> Result<AccessView> {
        self.with(|o| {
            let linked = o.meta.server.is_some();
            let id = ItemId::new(item);
            if !o.p.item_ids().unwrap_or_default().contains(&id) {
                return Err(invalid(format!("no item {item}")).with("field", "item"));
            }
            if to == fsip_protocol::spaces::MEMBERS && !linked && o.p.config.dynamic.is_none() {
                return Err(StudioError::new(
                    "needs_server",
                    "members-only items need a paired FSIP server",
                ));
            }
            let target = (to != "public").then_some(to);
            access::place(&o.p, &id, target)?;
            view_of(&o.p, linked)
        })
        .await
    }

    /// New link (tier "static" only). Link and passphrase only in this response.
    pub async fn access_link(&self, form: LinkForm) -> Result<NewLinkView> {
        self.with(|o| {
            let host =
                o.p.config
                    .server
                    .origins
                    .first()
                    .cloned()
                    .ok_or_else(|| invalid("store has no address").with("field", "host"))?;
            let own = Zeroizing::new(form.passphrase.clone());
            let (pass, generate) = match form.passphrase_mode.as_str() {
                "" | "generate" => (None, true),
                "own" => {
                    access::check_passphrase(&own)
                        .map_err(|e| cli_err(e).with("field", "passphrase"))?;
                    (Some(own.as_str()), false)
                }
                "none" => (None, false),
                m => return Err(invalid(format!("passphrase mode {m}"))),
            };
            let not_after = (form.days > 0).then(|| {
                UtcTime::now_system().plus_seconds(i64::from(form.days.min(3650)) * 86_400)
            });
            let label = fsip_protocol::user_text::sanitize_line(&form.label, 80);
            let l = access::new_link(
                &o.p,
                &form.space,
                &host,
                &label,
                pass,
                generate,
                not_after,
                None,
                &mut o.pw(),
            )?;
            Ok(NewLinkView {
                link: l.link.to_string(),
                passphrase: l.passphrase.map(|p| p.to_string()),
                locator: l.locator,
            })
        })
        .await
    }

    /// Revoke a link; with `rotate` also a new key.
    pub async fn access_revoke(&self, locator: &str, rotate: bool) -> Result<AccessView> {
        self.with(|o| {
            access::revoke_link(&o.p, locator, rotate, &mut o.pw())?;
            view_of(&o.p, o.meta.server.is_some())
        })
        .await
    }

    /// Rotate the key (new epoch).
    pub async fn access_rotate(&self, space: &str) -> Result<AccessView> {
        self.with(|o| {
            access::rotate(&o.p, space, &mut o.pw())?;
            view_of(&o.p, o.meta.server.is_some())
        })
        .await
    }

    /// Leak check: dry run of publishing; reports files that would name a
    /// non-public content item.
    pub async fn access_leak_check(&self) -> Result<LeakCheck> {
        let c = self.check(None).await?;
        let mut lines = Vec::new();
        let mut error = None;
        if let Some(e) = &c.server_error {
            lines.extend(e.message.lines().map(str::to_owned));
            for v in e.params.values() {
                lines.extend(v.lines().map(str::to_owned));
            }
            error = Some(e.message.clone());
        }
        let leaks = parse_leaks(&lines);
        if !leaks.is_empty() {
            error = None;
        }
        Ok(LeakCheck {
            ok: leaks.is_empty() && error.is_none(),
            leaks,
            error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_leak_lines() {
        let l = parse_leaks(&[
            "  - leak: fsip/pub/catalog/0.json names Secret Game (de.indie.secret)".into(),
            "other".into(),
        ]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].file, "fsip/pub/catalog/0.json");
        assert_eq!(l[0].what, "Secret Game");
        assert_eq!(l[0].item, "de.indie.secret");
    }
}
