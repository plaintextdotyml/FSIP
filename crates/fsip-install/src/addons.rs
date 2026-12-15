//! Add-ons (`relations.extends`, spec §7 "Limits and paths", change 2027-01-J1).
//!
//! An add-on is installed into its own folder `target_dir` inside the base's install
//! folder. It never overwrites a file of the base (in any of its
//! components, including unselected ones) or of another installed add-on: the
//! folder and its siblings (staging, previous version) must be free. The check
//! runs before the first chunk; a violation rejects the installation.

use crate::error::{InstallError, Result};

/// Consent of the base (spec §7 `extends` (b)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    /// The base lists the add-on in `relations.addons`.
    Listed,
    /// Base and add-on are signed via the same delegation.
    SameDelegation,
    /// Neither. Transition (K15): the reference client only warns in this version;
    /// the next version rejects.
    Unlisted,
}

/// Whether an add-on without the base's consent is still installed in this version
/// (transition version per K15). Collisions are always an error regardless.
pub const ALLOW_UNLISTED_TRANSITION: bool = true;

/// Checks an add-on before the first chunk: folder free (no collision with paths
/// of the base in all components or with folders of other add-ons) and consent.
/// Returns `Ok(true)` if it only warns (transition).
pub fn check_addon<'a>(
    base_paths: impl IntoIterator<Item = &'a str>,
    target_dir: &str,
    other_addon_dirs: impl IntoIterator<Item = &'a str>,
    consent: Consent,
) -> Result<bool> {
    let hits = fsip_protocol::relations::addon_collisions(base_paths, target_dir, other_addon_dirs);
    if !hits.is_empty() {
        return Err(InstallError::AddonCollision(hits));
    }
    match consent {
        Consent::Listed | Consent::SameDelegation => Ok(false),
        Consent::Unlisted if ALLOW_UNLISTED_TRANSITION => Ok(true),
        Consent::Unlisted => Err(InstallError::AddonNotListed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overwrite_is_refused_before_anything() {
        let base = ["bin/snake.exe", "data/hd/atlas0.pak", "lib/libc.so"];
        // Add-on with target_dir "bin" and file snake.exe replaces the main program.
        assert!(matches!(
            check_addon(base, "bin", [], Consent::Listed),
            Err(InstallError::AddonCollision(v)) if v == ["bin/snake.exe"]
        ));
        // An unselected component of the base counts too.
        assert!(check_addon(base, "data/hd", [], Consent::Listed).is_err());
        // A whole folder of the base.
        assert!(check_addon(base, ".", [], Consent::Listed).is_err());
        // A foreign add-on in the same folder.
        assert!(check_addon(base, "dlc/a", ["dlc/a"], Consent::SameDelegation).is_err());
        assert!(!check_addon(base, "dlc/a", ["dlc/b"], Consent::Listed).unwrap());
        // Transition: without being listed, only a warning.
        assert!(check_addon(base, "dlc/a", [], Consent::Unlisted).unwrap());
    }
}
