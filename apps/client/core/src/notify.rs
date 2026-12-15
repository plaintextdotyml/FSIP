//! Notifications (client guide §6, change 2027-01-J): one list across all stores (bell in
//! the frame). Every entry has a class and a type from a fixed list; the UI builds
//! the text. Free text from a store appears only as the title of a
//! signed post, sanitized and shortened to 80 characters, with the verified name
//! of the store. User texts never appear.
//!
//! Anti-spam budgets are set by the client alone ([`news_budget`], a pure function):
//! per store at most one single news entry in 24 h (further ones are
//! grouped), system notifications for news only after opting in, per store
//! at most one in 24 h and three in 7 days, across all stores three in 24 h, none
//! for stores with an unconfirmed server ID, none (except security) while a program
//! launched by the client is running. A post notifies at most once.
//! Retention: 200 entries or 90 days. No server learns what was shown.

use serde::{Deserialize, Serialize};

use fsip_protocol::ServerId;

use crate::core::ClientCore;
use crate::error::Result;
use crate::net::Transport;

/// Notification classes of this version.
pub const CLASSES: [&str; 5] = ["security", "updates", "downloads", "access", "news"];
/// Maximum number of stored entries.
pub const KEEP_MAX: usize = 200;
/// Retention in seconds (90 days).
pub const KEEP_SECS: i64 = 90 * 86_400;
/// Maximum length of a post title in a notification.
pub const TITLE_MAX: usize = 80;

const DAY: i64 = 86_400;

/// Target of an entry: always a client view, never a network address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Target {
    /// Library entry.
    Library {
        /// Server.
        server: String,
        /// Content.
        item: String,
    },
    /// Product page.
    Product {
        /// Server.
        server: String,
        /// Content.
        item: String,
    },
    /// Post of a news feed.
    Post {
        /// Server.
        server: String,
        /// Feed.
        feed: String,
        /// Post.
        post: String,
    },
    /// All posts of a feed.
    Feed {
        /// Server.
        server: String,
        /// Feed.
        feed: String,
    },
    /// Store.
    Store {
        /// Server.
        server: String,
    },
    /// Downloads.
    Downloads,
    /// Manage stores.
    Servers,
    /// Decisions about the user (client dialog, `feedback@1`).
    Decisions {
        /// Server.
        server: String,
    },
}

/// An entry of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// ID (database).
    #[serde(default)]
    pub id: i64,
    /// Class (`security`, `updates`, `downloads`, `access`, `news`).
    pub class: String,
    /// Typ, z. B. `downloads.done`, `news.post`, `news.many`.
    pub kind: String,
    /// Server.
    pub server_id: Option<String>,
    /// Verified store name (host for an unconfirmed server ID).
    pub store: Option<String>,
    /// Content.
    pub item: Option<String>,
    /// Name of the content.
    pub item_name: Option<String>,
    /// Title of a signed post (sanitized, at most 80 characters).
    pub title: Option<String>,
    /// Count (grouped entries).
    pub count: Option<u32>,
    /// Date (e.g. end of a right, Unix seconds).
    pub date: Option<i64>,
    /// Version or reason.
    pub detail: Option<String>,
    /// Target.
    pub target: Target,
    /// Created (Unix seconds).
    pub created: i64,
    /// Read.
    #[serde(default)]
    pub read: bool,
    /// Intended as a system notification.
    #[serde(default)]
    pub os: bool,
}

/// List for the bell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoticesView {
    /// Entries, newest first.
    pub items: Vec<Notice>,
    /// There are unread entries.
    pub unread: bool,
    /// Unread entries of class `security` (its own dot style).
    pub security_unread: bool,
}

/// Global settings (Settings → Notifications).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySettings {
    /// System notifications overall (default off).
    #[serde(default)]
    pub os: bool,
    /// Classes that may appear as system notifications.
    #[serde(default = "default_os_classes")]
    pub os_classes: Vec<String>,
    /// Classes in the list (security is always included).
    #[serde(default = "default_list_classes")]
    pub list_classes: Vec<String>,
    /// Set by the policy (display only).
    #[serde(default)]
    pub locked: bool,
}

fn default_os_classes() -> Vec<String> {
    ["security", "updates", "downloads", "access"]
        .map(str::to_owned)
        .to_vec()
}

fn default_list_classes() -> Vec<String> {
    CLASSES.map(str::to_owned).to_vec()
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            os: false,
            os_classes: default_os_classes(),
            list_classes: default_list_classes(),
            locked: false,
        }
    }
}

/// News per store: `off`, `list` (default for installed content) or `os`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreNews {
    /// Off.
    Off,
    /// In the list.
    List,
    /// Also as a system notification (only posts with `notify: "alert"`).
    Os,
}

/// Settings per store (store menu → Notifications).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreNotify {
    /// News.
    pub news: StoreNews,
    /// Offers (`sale`), only after explicitly opting in.
    #[serde(default)]
    pub offers: bool,
    /// Explicitly set (otherwise the default from "installed?").
    #[serde(default)]
    pub explicit: bool,
}

/// Previous news entries the budget considers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewsMark<'a> {
    /// Store.
    pub store: &'a str,
    /// Time.
    pub at: i64,
    /// Single entry (not grouped).
    pub single: bool,
    /// Shown as a system notification.
    pub os: bool,
}

/// Situation for the budget decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewsCase {
    /// Now (secured time).
    pub now: i64,
    /// The post asks for a system notification (`notify: "alert"`).
    pub alert: bool,
    /// The post is an offer (`sale`).
    pub sale: bool,
    /// The user turned on system notifications for the store.
    pub store_os: bool,
    /// The user turned on offers for the store.
    pub store_offers: bool,
    /// The main switch and class `news` allow system notifications.
    pub global_os: bool,
    /// Server ID confirmed.
    pub confirmed: bool,
    /// A program launched by the client is running (quiet time).
    pub quiet: bool,
}

/// Result: in the list single or grouped, not shown, system yes/no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewsDecision {
    /// Show in the list.
    pub list: bool,
    /// As a single entry (otherwise "n new posts from …").
    pub single: bool,
    /// System notification.
    pub os: bool,
}

/// Budget for a new post (pure function; limits not negotiable by the store).
pub fn news_budget(history: &[NewsMark<'_>], store: &str, c: NewsCase) -> NewsDecision {
    if c.sale && !c.store_offers {
        return NewsDecision {
            list: false,
            single: false,
            os: false,
        };
    }
    let day = c.now - DAY;
    let week = c.now - 7 * DAY;
    let single = !history
        .iter()
        .any(|m| m.store == store && m.single && m.at > day);
    let store_os_day = history
        .iter()
        .filter(|m| m.store == store && m.os && m.at > day)
        .count();
    let store_os_week = history
        .iter()
        .filter(|m| m.store == store && m.os && m.at > week)
        .count();
    let all_os_day = history.iter().filter(|m| m.os && m.at > day).count();
    let os = c.alert
        && c.store_os
        && c.global_os
        && c.confirmed
        && !c.quiet
        && store_os_day < 1
        && store_os_week < 3
        && all_os_day < 3;
    NewsDecision {
        list: true,
        single,
        os,
    }
}

/// Title of a post for a notification: remove control, direction and invisible
/// characters, collapse whitespace, limit combining characters, shorten to 80
/// characters (spec §16 "Client duties" no. 2, client guide §6.1).
pub fn clean_title(s: &str) -> String {
    let mut out = String::new();
    let mut combining = 0;
    let mut space = false;
    for c in s.chars() {
        let cp = c as u32;
        let invisible = matches!(cp,
            0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xFEFF
            | 0xE0000..=0xE007F);
        if c.is_control() || invisible {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        let is_combining = matches!(cp, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F);
        if is_combining {
            combining += 1;
            if combining > 4 {
                continue;
            }
        } else {
            combining = 0;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.chars().count() > TITLE_MAX {
        let mut t: String = out.chars().take(TITLE_MAX - 1).collect();
        t = t.trim_end().to_owned();
        t.push('…');
        return t;
    }
    out
}

const SETTINGS_KEY: &str = "notify";

fn store_key(id: &ServerId) -> String {
    format!("notify.store.{id}")
}

fn seen_key(id: &ServerId) -> String {
    format!("notify.seen.{id}")
}

impl<T: Transport> ClientCore<T> {
    /// Global settings; the policy (`ui.notifications`) wins.
    pub fn notify_settings(&self) -> Result<NotifySettings> {
        let mut s: NotifySettings = self.db.setting(SETTINGS_KEY)?.unwrap_or_default();
        if let Some(os) = self.policy.ui.notifications.os {
            s.os = os;
            s.locked = true;
        }
        Ok(s)
    }

    /// Save settings (security always stays in the list).
    pub fn set_notify_settings(&self, mut s: NotifySettings) -> Result<NotifySettings> {
        s.list_classes.retain(|c| CLASSES.contains(&c.as_str()));
        if !s.list_classes.iter().any(|c| c == "security") {
            s.list_classes.push("security".into());
        }
        s.os_classes.retain(|c| CLASSES.contains(&c.as_str()));
        s.locked = false;
        self.db.put_setting(SETTINGS_KEY, &s)?;
        self.notify_settings()
    }

    /// News setting of a store (default: "In the list" for installed content).
    pub fn store_notify(&self, id: &ServerId) -> Result<StoreNotify> {
        if let Some(s) = self.db.setting::<StoreNotify>(&store_key(id))? {
            return Ok(s);
        }
        let installed = self
            .db
            .library::<crate::library::LibraryRecord>()?
            .iter()
            .any(|l| &l.server_id == id);
        Ok(StoreNotify {
            news: if installed {
                StoreNews::List
            } else {
                StoreNews::Off
            },
            offers: false,
            explicit: false,
        })
    }

    /// Set the news setting of a store.
    pub fn set_store_notify(&self, id: &ServerId, mut s: StoreNotify) -> Result<StoreNotify> {
        s.explicit = true;
        if self.policy.ui.notifications.store_news == Some(false) && s.news == StoreNews::Os {
            s.news = StoreNews::List;
        }
        self.db.put_setting(&store_key(id), &s)?;
        Ok(s)
    }

    /// List for the bell (newest first), cleaned up per retention.
    pub fn notices(&self) -> Result<NoticesView> {
        self.db.notices_prune(self.now() - KEEP_SECS, KEEP_MAX)?;
        let items: Vec<Notice> = self.db.notices()?;
        Ok(NoticesView {
            unread: items.iter().any(|n| !n.read),
            security_unread: items.iter().any(|n| !n.read && n.class == "security"),
            items,
        })
    }

    /// Mark as read (`None` = all).
    pub fn notices_read(&self, id: Option<i64>) -> Result<NoticesView> {
        self.db.notices_mark_read(id)?;
        self.notices()
    }

    /// Adds an entry (`dedupe`: each key at most once). Returns
    /// the entry if it is new.
    pub(crate) fn notice_add(&self, mut n: Notice, dedupe: &str) -> Option<Notice> {
        let s = self.notify_settings().unwrap_or_default();
        if n.class != "security" && !s.list_classes.iter().any(|c| c == &n.class) {
            return None;
        }
        if n.class != "news" {
            // Quiet time: no system notification except security.
            let quiet = n.class != "security" && self.processes.any_running();
            n.os = s.os && s.os_classes.iter().any(|c| c == &n.class) && !quiet;
        }
        n.created = self.now();
        match self.db.notice_insert(&n, dedupe) {
            Ok(Some(id)) => {
                n.id = id;
                let _ = self.notices_tx.send(n.clone());
                Some(n)
            }
            _ => None,
        }
    }

    fn store_label(&self, id: &ServerId) -> Option<String> {
        let s = self
            .servers()
            .ok()?
            .into_iter()
            .find(|s| s.id == id.to_string())?;
        Some(if s.badge == "unconfirmed" || s.badge == "alarm" {
            s.host
        } else {
            s.name
        })
    }

    /// Producer for jobs: done or failed (user jobs), automatically
    /// installed updates (grouped per day).
    pub(crate) fn notice_job(&self, j: &crate::downloads::model::JobRecord) -> Option<Notice> {
        use crate::downloads::model::{JobClass, JobKind, JobState};
        let server = j.server_id.to_string();
        let base = Notice {
            id: 0,
            class: "downloads".into(),
            kind: String::new(),
            server_id: Some(server.clone()),
            store: self.store_label(&j.server_id),
            item: Some(j.item_id.clone()),
            item_name: Some(j.name.clone()),
            title: None,
            count: None,
            date: None,
            detail: None,
            target: Target::Library {
                server: server.clone(),
                item: j.item_id.clone(),
            },
            created: 0,
            read: false,
            os: false,
        };
        match (j.state, j.class, j.kind) {
            (JobState::Done, JobClass::User, _) => self.notice_add(
                Notice {
                    kind: "downloads.done".into(),
                    ..base
                },
                &format!("job:{}:done", j.id),
            ),
            (JobState::Failed, JobClass::User, _) => self.notice_add(
                Notice {
                    kind: "downloads.failed".into(),
                    target: Target::Downloads,
                    ..base
                },
                &format!("job:{}:failed", j.id),
            ),
            (JobState::Done, JobClass::Auto | JobClass::Required, JobKind::Update) => {
                let day = self.now() / DAY;
                let n = self.db.notice_bump(&format!("updates:{day}")).ok()?;
                if n > 1 {
                    // "3 updates were installed today": the grouped entry was incremented.
                    return None;
                }
                self.notice_add(
                    Notice {
                        class: "updates".into(),
                        kind: "updates.installed".into(),
                        ..base
                    },
                    &format!("updates:{day}"),
                )
            }
            _ => None,
        }
    }

    /// Producer: right ended (from a verified list).
    pub(crate) fn notice_access_ended(
        &self,
        id: &ServerId,
        item: &str,
        name: &str,
        reason: Option<String>,
    ) -> Option<Notice> {
        self.notice_add(
            Notice {
                id: 0,
                class: "access".into(),
                kind: "access.ended".into(),
                server_id: Some(id.to_string()),
                store: self.store_label(id),
                item: Some(item.to_owned()),
                item_name: Some(name.to_owned()),
                title: None,
                count: None,
                date: None,
                detail: reason,
                target: Target::Library {
                    server: id.to_string(),
                    item: item.to_owned(),
                },
                created: 0,
                read: false,
                os: false,
            },
            &format!("access-ended:{id}:{item}:{}", self.now() / DAY),
        )
    }

    /// Producer: store locked (server ID or keys without a valid transition).
    pub(crate) fn notice_alarm(&self, id: &ServerId, host: &str) -> Option<Notice> {
        self.notice_add(
            Notice {
                id: 0,
                class: "security".into(),
                kind: "security.alarm".into(),
                server_id: Some(id.to_string()),
                store: Some(host.to_owned()),
                item: None,
                item_name: None,
                title: None,
                count: None,
                date: None,
                detail: None,
                target: Target::Servers,
                created: 0,
                read: false,
                os: false,
            },
            &format!("alarm:{id}"),
        )
    }

    /// Producer: sign-in expired (background, at most every 7 days per server).
    pub(crate) fn notice_login_expired(&self, id: &ServerId) -> Option<Notice> {
        self.notice_add(
            Notice {
                id: 0,
                class: "access".into(),
                kind: "access.login_expired".into(),
                server_id: Some(id.to_string()),
                store: self.store_label(id),
                item: None,
                item_name: None,
                title: None,
                count: None,
                date: None,
                detail: None,
                target: Target::Store {
                    server: id.to_string(),
                },
                created: 0,
                read: false,
                os: false,
            },
            &format!("login-expired:{id}:{}", self.now() / (7 * DAY)),
        )
    }

    /// Producer: rights ending in 14 or 3 days (from the stored, verified
    /// list; no network).
    pub(crate) fn notices_access_ending(&self, id: &ServerId) -> Vec<Notice> {
        let Ok(rec) = self.record(id) else {
            return Vec::new();
        };
        let Some(ents) = rec.account.entitlements.as_ref() else {
            return Vec::new();
        };
        let now = self.now();
        let installed: std::collections::BTreeMap<String, String> = self
            .db
            .library::<crate::library::LibraryRecord>()
            .unwrap_or_default()
            .into_iter()
            .filter(|l| &l.server_id == id)
            .map(|l| (l.item_id.clone(), l.name.clone()))
            .collect();
        let mut out = Vec::new();
        for e in ents.items.items.iter().filter(|e| e.is_active()) {
            let (Some(until), Some(name)) = (e.valid_until, installed.get(e.item.as_str())) else {
                continue;
            };
            let left = until.unix() - now;
            let step = if left <= 0 {
                continue;
            } else if left <= 3 * DAY {
                3
            } else if left <= 14 * DAY {
                14
            } else {
                continue;
            };
            if let Some(n) = self.notice_add(
                Notice {
                    id: 0,
                    class: "access".into(),
                    kind: "access.ending".into(),
                    server_id: Some(id.to_string()),
                    store: self.store_label(id),
                    item: Some(e.item.to_string()),
                    item_name: Some(name.clone()),
                    title: None,
                    count: None,
                    date: Some(until.unix()),
                    detail: None,
                    target: Target::Library {
                        server: id.to_string(),
                        item: e.item.to_string(),
                    },
                    created: 0,
                    read: false,
                    // "Ends in 3 days" may appear as a system notification.
                    os: false,
                },
                &format!("access-ending:{id}:{}:{step}", e.item),
            ) {
                let mut n = n;
                if step == 14 && n.os {
                    n.os = false;
                    let _ = self.db.notice_set_os(n.id, false);
                }
                out.push(n);
            }
        }
        out
    }

    /// Producer: new posts of this store's feeds (the store's feed and feeds of
    /// installed content), from the verified snapshot, without additional contact.
    /// The first time per store, existing posts are only remembered.
    pub async fn collect_news(&self, id: &ServerId) -> Vec<Notice> {
        let Ok(setting) = self.store_notify(id) else {
            return Vec::new();
        };
        if setting.news == StoreNews::Off {
            return Vec::new();
        }
        let Ok(rec) = self.record(id) else {
            return Vec::new();
        };
        if rec.alarm.is_some() {
            return Vec::new();
        }
        let mut feeds: Vec<fsip_protocol::ItemId> = Vec::new();
        if let Ok((Some(head), _)) = self.catalog(id).await {
            feeds.extend(head.news);
        }
        if let Ok(lib) = self.db.library::<crate::library::LibraryRecord>() {
            for l in lib.iter().filter(|l| &l.server_id == id) {
                if let Ok(mut ctx) = self.ctx(id) {
                    let page: Option<fsip_protocol::Item> = ctx
                        .target(self, &fsip_protocol::snapshot::names::item(&l.item_id))
                        .await
                        .ok()
                        .flatten();
                    let _ = self.finish(&mut ctx);
                    if let Some(n) = page.and_then(|p| p.news) {
                        if !feeds.contains(&n.feed) {
                            feeds.push(n.feed);
                        }
                    }
                }
            }
        }
        let Ok(l) = self.localizer(id).await else {
            return Vec::new();
        };
        let first_time = self
            .db
            .setting::<Vec<String>>(&seen_key(id))
            .ok()
            .flatten()
            .is_none();
        let mut seen: Vec<String> = self
            .db
            .setting(&seen_key(id))
            .ok()
            .flatten()
            .unwrap_or_default();
        let s = self.notify_settings().unwrap_or_default();
        let global_os = s.os && s.os_classes.iter().any(|c| c == "news");
        let store = self.store_label(id).unwrap_or_default();
        let mut out = Vec::new();
        for feed in feeds {
            let Ok(Some(head)) = self.news_part(id, feed.as_str(), 0).await else {
                continue;
            };
            // Oldest first, so grouping and budget follow time.
            for p in head.posts.iter().rev() {
                let key = format!("{feed}/{}", p.id);
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key.clone());
                if first_time || p.notify() == fsip_protocol::news::Notify::None {
                    continue;
                }
                let history = self.db.news_marks(self.now() - 7 * DAY).unwrap_or_default();
                let marks: Vec<NewsMark<'_>> = history
                    .iter()
                    .map(|(st, at, single, os)| NewsMark {
                        store: st.as_str(),
                        at: *at,
                        single: *single,
                        os: *os,
                    })
                    .collect();
                let d = news_budget(
                    &marks,
                    &id.to_string(),
                    NewsCase {
                        now: self.now(),
                        alert: p.notify() == fsip_protocol::news::Notify::Alert,
                        sale: p.kind == fsip_protocol::news::PostType::Sale,
                        store_os: setting.news == StoreNews::Os,
                        store_offers: setting.offers,
                        global_os,
                        confirmed: rec.confirmed,
                        quiet: self.processes.any_running(),
                    },
                );
                if !d.list {
                    continue;
                }
                let server = id.to_string();
                if !d.single {
                    let day = self.now() / DAY;
                    let bucket = format!("news-many:{id}:{day}");
                    if self.db.notice_bump(&bucket).unwrap_or(0) > 1 {
                        continue;
                    }
                    if let Some(n) = self.notice_add_news(
                        Notice {
                            id: 0,
                            class: "news".into(),
                            kind: "news.many".into(),
                            server_id: Some(server.clone()),
                            store: Some(store.clone()),
                            item: None,
                            item_name: None,
                            title: None,
                            count: Some(1),
                            date: None,
                            detail: None,
                            target: Target::Feed {
                                server: server.clone(),
                                feed: feed.to_string(),
                            },
                            created: 0,
                            read: false,
                            os: false,
                        },
                        &bucket,
                    ) {
                        out.push(n);
                    }
                    continue;
                }
                if let Some(n) = self.notice_add_news(
                    Notice {
                        id: 0,
                        class: "news".into(),
                        kind: "news.post".into(),
                        server_id: Some(server.clone()),
                        store: Some(store.clone()),
                        item: p.item.as_ref().map(ToString::to_string),
                        item_name: None,
                        title: Some(clean_title(&l.text(&p.title))),
                        count: None,
                        date: None,
                        detail: Some(p.kind.as_str().into()),
                        target: Target::Post {
                            server: server.clone(),
                            feed: feed.to_string(),
                            post: p.id.clone(),
                        },
                        created: 0,
                        read: false,
                        os: d.os,
                    },
                    &format!("news:{id}:{key}"),
                ) {
                    out.push(n);
                }
            }
        }
        if seen.len() > 2000 {
            let cut = seen.len() - 2000;
            seen.drain(..cut);
        }
        let _ = self.db.put_setting(&seen_key(id), &seen);
        out
    }

    fn notice_add_news(&self, mut n: Notice, dedupe: &str) -> Option<Notice> {
        let s = self.notify_settings().unwrap_or_default();
        if !s.list_classes.iter().any(|c| c == "news") {
            return None;
        }
        n.created = self.now();
        match self.db.notice_insert(&n, dedupe) {
            Ok(Some(id)) => {
                n.id = id;
                let _ = self.notices_tx.send(n.clone());
                Some(n)
            }
            _ => None,
        }
    }

    /// Removes all entries of a store (when the store is removed).
    /// Personal notices (`notices@1`, spec §9): only known types, without server text;
    /// the UI builds the sentence from `kind`. Only after a user action or in the
    /// enabled background run.
    pub async fn notices_fetch(&self, id: &ServerId) -> Result<usize> {
        let rec = self.record(id)?;
        if !rec.manifest.has_profile("notices") || rec.account.sub.is_none() {
            return Ok(0);
        }
        let key = format!("notices_cursor:{id}");
        let after: String = self.db.setting(&key)?.unwrap_or_default();
        let path = if after.is_empty() {
            "notices?limit=100".to_owned()
        } else {
            format!("notices?after={}&limit=100", enc_cursor(&after))
        };
        let resp = self.me_request(&rec, "GET", &path).await?;
        if resp.status != 200 {
            return Ok(0);
        }
        let list: fsip_protocol::notices::NoticeList = serde_json::from_slice(&resp.body)
            .map_err(|e| crate::error::ClientError::Protocol(e.into()))?;
        let server = id.to_string();
        let mut n = 0;
        for x in list.notices.iter().filter(|x| x.is_known()) {
            let (class, target) = match x.kind.as_str() {
                "feedback.decision" | "report.decision" => (
                    "access",
                    Target::Decisions {
                        server: server.clone(),
                    },
                ),
                k if k.starts_with("feedback.") => (
                    "news",
                    match &x.target.item {
                        Some(i) => Target::Product {
                            server: server.clone(),
                            item: clean_title(i),
                        },
                        None => Target::Store {
                            server: server.clone(),
                        },
                    },
                ),
                _ => (
                    "access",
                    Target::Store {
                        server: server.clone(),
                    },
                ),
            };
            let added = self.notice_add(
                Notice {
                    id: 0,
                    class: class.into(),
                    kind: format!("personal.{}", x.kind),
                    server_id: Some(server.clone()),
                    store: self.store_label(id),
                    item: None,
                    item_name: None,
                    title: None,
                    count: None,
                    date: Some(x.created_at.unix()),
                    detail: None,
                    target,
                    created: 0,
                    read: false,
                    os: false,
                },
                &format!("personal:{id}:{}", clean_title(&x.id)),
            );
            if added.is_some() {
                n += 1;
            }
        }
        if let Some(c) = list.cursor.filter(|c| c.len() <= 64) {
            self.db.put_setting(&key, &c)?;
        }
        Ok(n)
    }

    pub(crate) fn notices_forget(&self, id: &ServerId) {
        let _ = self.db.notices_delete_server(&id.to_string());
        let _ = self.db.delete_setting(&seen_key(id));
        let _ = self.db.delete_setting(&store_key(id));
    }
}

fn enc_cursor(s: &str) -> String {
    s.bytes()
        .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(now: i64) -> NewsCase {
        NewsCase {
            now,
            alert: true,
            sale: false,
            store_os: true,
            store_offers: false,
            global_os: true,
            confirmed: true,
            quiet: false,
        }
    }

    #[test]
    fn budget_per_store_and_total() {
        let now = 100 * DAY;
        let mut hist: Vec<(String, i64, bool, bool)> = Vec::new();
        let mut os = 0;
        let mut singles = 0;
        // Ten posts with `alert` in one hour: one single entry, one
        // system notification, the rest grouped.
        for i in 0..10 {
            let marks: Vec<NewsMark<'_>> = hist
                .iter()
                .map(|(s, a, si, o)| NewsMark {
                    store: s,
                    at: *a,
                    single: *si,
                    os: *o,
                })
                .collect();
            let d = news_budget(&marks, "a", case(now + i * 300));
            os += usize::from(d.os);
            singles += usize::from(d.single);
            hist.push(("a".into(), now + i * 300, d.single, d.os));
        }
        assert_eq!((os, singles), (1, 1));
        // Three stores on the same day one each, the fourth none anymore (3 per 24 h in total).
        let mut hist: Vec<(String, i64, bool, bool)> = Vec::new();
        let mut shown = Vec::new();
        for s in ["a", "b", "c", "d"] {
            let marks: Vec<NewsMark<'_>> = hist
                .iter()
                .map(|(st, a, si, o)| NewsMark {
                    store: st,
                    at: *a,
                    single: *si,
                    os: *o,
                })
                .collect();
            let d = news_budget(&marks, s, case(now));
            shown.push(d.os);
            hist.push((s.into(), now, d.single, d.os));
        }
        assert_eq!(shown, [true, true, true, false]);
        // Three per week per store.
        let week: Vec<NewsMark<'_>> = (1..=3)
            .map(|d| NewsMark {
                store: "a",
                at: now - d * DAY - 10,
                single: true,
                os: true,
            })
            .collect();
        assert!(!news_budget(&week, "a", case(now)).os);
        // Unconfirmed, not opted in, during quiet time, offer without consent.
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    confirmed: false,
                    ..case(now)
                }
            )
            .os
        );
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    store_os: false,
                    ..case(now)
                }
            )
            .os
        );
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    global_os: false,
                    ..case(now)
                }
            )
            .os
        );
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    quiet: true,
                    ..case(now)
                }
            )
            .os
        );
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    sale: true,
                    ..case(now)
                }
            )
            .list
        );
        assert!(
            !news_budget(
                &[],
                "a",
                NewsCase {
                    alert: false,
                    ..case(now)
                }
            )
            .os
        );
    }

    #[test]
    fn title_sanitized_and_shortened() {
        let t = clean_title(&format!("A\u{202e}B\u{200b}C\n\n  D{}", "x".repeat(300)));
        assert!(t.starts_with("ABC D"));
        assert_eq!(t.chars().count(), TITLE_MAX);
        assert!(t.ends_with('…'));
        let z = clean_title(&format!("e{}", "\u{0301}".repeat(200)));
        assert_eq!(z.chars().count(), 5);
        assert_eq!(clean_title("\u{e0041}Tag\u{feff}"), "Tag");
    }
}
