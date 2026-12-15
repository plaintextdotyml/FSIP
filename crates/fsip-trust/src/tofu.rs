//! Trust on first use (TOFU, spec §4 "First contact" steps 3–4).

use std::collections::BTreeMap;

use fsip_protocol::ServerId;
use serde::{Deserialize, Serialize};

use crate::error::{Result, TrustError};

/// Remembered server ID of an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedServer {
    /// Server-ID.
    pub server_id: ServerId,
    /// Confirmed by an independent source (policy, directory, offline bundle, DNSSEC).
    pub confirmed: bool,
}

/// Store for remembered server IDs. The client persists it
/// (in managed mode in a folder writable only by admins, appendix B2).
pub trait TofuStore {
    /// Store error.
    type Error: std::error::Error + Send + Sync + 'static;
    /// Remembered ID for the address.
    fn get(&self, origin: &str) -> std::result::Result<Option<PinnedServer>, Self::Error>;
    /// Remember an ID.
    fn put(&mut self, origin: &str, pin: PinnedServer) -> std::result::Result<(), Self::Error>;
    /// Forget a remembered ID (the user removed the server and chose "Forget
    /// server ID"). The next contact counts as first contact again.
    fn remove(&mut self, origin: &str) -> std::result::Result<(), Self::Error>;
}

/// In-memory store (tests, tools). Serializable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryTofuStore {
    /// Address → remembered ID.
    pub pins: BTreeMap<String, PinnedServer>,
}

impl TofuStore for MemoryTofuStore {
    type Error = std::convert::Infallible;
    fn get(&self, origin: &str) -> std::result::Result<Option<PinnedServer>, Self::Error> {
        Ok(self.pins.get(origin).copied())
    }
    fn put(&mut self, origin: &str, pin: PinnedServer) -> std::result::Result<(), Self::Error> {
        self.pins.insert(origin.to_owned(), pin);
        Ok(())
    }
    fn remove(&mut self, origin: &str) -> std::result::Result<(), Self::Error> {
        self.pins.remove(origin);
        Ok(())
    }
}

/// Result of the TOFU check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TofuOutcome {
    /// First contact, independently confirmed.
    NewConfirmed,
    /// First contact without an independent source: show as "unconfirmed".
    NewUnconfirmed,
    /// Known and equal.
    Known {
        /// Confirmed?
        confirmed: bool,
    },
}

/// Checks the presented server ID against an independent source and the store.
///
/// * Independent source present and different → error.
/// * Remembered ID different → [`TrustError::TofuMismatch`] (alarm, as with SSH).
/// * Otherwise the ID is remembered (or the confirmation is added).
pub fn tofu_check<S: TofuStore>(
    store: &mut S,
    origin: &str,
    presented: ServerId,
    independent: Option<ServerId>,
) -> Result<TofuOutcome> {
    let map = |e: S::Error| TrustError::Store(e.to_string());
    if let Some(ind) = independent {
        if ind != presented {
            return Err(TrustError::ServerIdMismatch {
                expected: ind,
                actual: presented,
            });
        }
    }
    let confirmed_now = independent.is_some();
    match store.get(origin).map_err(map)? {
        Some(pin) if pin.server_id != presented => Err(TrustError::TofuMismatch {
            origin: origin.to_owned(),
            pinned: pin.server_id,
            presented,
        }),
        Some(pin) => {
            let confirmed = pin.confirmed || confirmed_now;
            if confirmed != pin.confirmed {
                store
                    .put(origin, PinnedServer { confirmed, ..pin })
                    .map_err(map)?;
            }
            Ok(TofuOutcome::Known { confirmed })
        }
        None => {
            store
                .put(
                    origin,
                    PinnedServer {
                        server_id: presented,
                        confirmed: confirmed_now,
                    },
                )
                .map_err(map)?;
            Ok(if confirmed_now {
                TofuOutcome::NewConfirmed
            } else {
                TofuOutcome::NewUnconfirmed
            })
        }
    }
}

/// Replaces the remembered ID of an address with the presented one after the user
/// explicitly agreed (server was removed, operator has new keys).
///
/// An independent source stays binding: if it differs from the presented ID, that is
/// an error and the remembered state stays unchanged. Without an independent source
/// the new ID counts as "unconfirmed" (as on first contact).
pub fn tofu_replace<S: TofuStore>(
    store: &mut S,
    origin: &str,
    presented: ServerId,
    independent: Option<ServerId>,
) -> Result<TofuOutcome> {
    let map = |e: S::Error| TrustError::Store(e.to_string());
    if let Some(ind) = independent {
        if ind != presented {
            return Err(TrustError::ServerIdMismatch {
                expected: ind,
                actual: presented,
            });
        }
    }
    let confirmed = independent.is_some();
    store
        .put(
            origin,
            PinnedServer {
                server_id: presented,
                confirmed,
            },
        )
        .map_err(map)?;
    Ok(if confirmed {
        TofuOutcome::NewConfirmed
    } else {
        TofuOutcome::NewUnconfirmed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsip_protocol::Sha256Hash;

    fn id(b: u8) -> ServerId {
        ServerId(Sha256Hash::from_bytes([b; 32]))
    }

    #[test]
    fn tofu_flow() {
        let mut s = MemoryTofuStore::default();
        assert_eq!(
            tofu_check(&mut s, "a.de", id(1), None).unwrap(),
            TofuOutcome::NewUnconfirmed
        );
        assert_eq!(
            tofu_check(&mut s, "a.de", id(1), None).unwrap(),
            TofuOutcome::Known { confirmed: false }
        );
        assert!(matches!(
            tofu_check(&mut s, "a.de", id(2), None),
            Err(TrustError::TofuMismatch { .. })
        ));
        assert_eq!(
            tofu_check(&mut s, "a.de", id(1), Some(id(1))).unwrap(),
            TofuOutcome::Known { confirmed: true }
        );
        assert!(tofu_check(&mut s, "b.de", id(3), Some(id(4))).is_err());
        assert_eq!(
            tofu_check(&mut s, "b.de", id(3), Some(id(3))).unwrap(),
            TofuOutcome::NewConfirmed
        );
    }

    #[test]
    fn replace_and_forget() {
        let mut s = MemoryTofuStore::default();
        tofu_check(&mut s, "a.de", id(1), Some(id(1))).unwrap();
        // Independent source contradicts the new ID: hard no, the pin stays.
        assert!(matches!(
            tofu_replace(&mut s, "a.de", id(2), Some(id(1))),
            Err(TrustError::ServerIdMismatch { .. })
        ));
        assert_eq!(s.get("a.de").unwrap().unwrap().server_id, id(1));
        // Consent without an independent source: new ID, unconfirmed.
        assert_eq!(
            tofu_replace(&mut s, "a.de", id(2), None).unwrap(),
            TofuOutcome::NewUnconfirmed
        );
        assert_eq!(
            tofu_check(&mut s, "a.de", id(2), None).unwrap(),
            TofuOutcome::Known { confirmed: false }
        );
        s.remove("a.de").unwrap();
        assert_eq!(
            tofu_check(&mut s, "a.de", id(3), None).unwrap(),
            TofuOutcome::NewUnconfirmed
        );
    }
}
