//! System browser (spec §5: embedded browsers are forbidden for sign-in).

use crate::error::{AuthError, Result};

/// Opens a URL in the system browser.
pub trait BrowserOpener: Send + Sync {
    /// Opens `url`.
    fn open(&self, url: &str) -> Result<()>;
}

/// The system's default browser via the `open` crate.
#[cfg(feature = "system-browser")]
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemBrowser;

#[cfg(feature = "system-browser")]
impl BrowserOpener for SystemBrowser {
    fn open(&self, url: &str) -> Result<()> {
        if !(url.starts_with("https://")
            || url.starts_with("http://127.0.0.1")
            || url.starts_with("http://localhost"))
        {
            return Err(AuthError::Browser(format!("https URLs only: {url}")));
        }
        open::that_detached(url).map_err(|e| AuthError::Browser(e.to_string()))
    }
}

/// Records the URL instead of opening a browser (tests, manual copying).
#[derive(Debug, Default)]
pub struct CapturingBrowser {
    /// Opened URLs.
    pub opened: std::sync::Mutex<Vec<String>>,
}

impl BrowserOpener for CapturingBrowser {
    fn open(&self, url: &str) -> Result<()> {
        self.opened
            .lock()
            .map_err(|_| AuthError::Browser("lock".into()))?
            .push(url.to_owned());
        Ok(())
    }
}
