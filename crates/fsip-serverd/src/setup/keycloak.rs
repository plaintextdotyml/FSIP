//! Keycloak template: realm `fsip` (from `deploy/keycloak/fsip-realm.json`) with this
//! server's audience, plus start instructions.

use std::path::{Path, PathBuf};

use crate::lang::Lang;

const REALM: &str = include_str!("../../../../deploy/keycloak/fsip-realm.json");

/// Realm with `aud` = `public_url`.
pub fn realm(public_url: &str) -> String {
    REALM.replace("\"http://localhost:8080\"", &format!("{public_url:?}"))
}

/// Instructions.
pub fn readme(issuer: &str, lang: Lang) -> String {
    let host = issuer.split("/realms/").next().unwrap_or(issuer).to_owned();
    match lang {
        Lang::De => format!(
            "Keycloak für FSIP\n=================\n\n\
             1. Keycloak starten (Docker), Realm importieren:\n\n\
             docker run -d --name keycloak -p 8081:8080 \\\n  \
             -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=<sicheres-passwort> \\\n  \
             -e KC_HOSTNAME={host} -e KC_PROXY_HEADERS=xforwarded -e KC_HTTP_ENABLED=true \\\n  \
             -v \"$PWD/fsip-realm.json:/opt/keycloak/data/import/fsip-realm.json:ro\" \\\n  \
             quay.io/keycloak/keycloak:26.4 start --import-realm\n\n\
             2. {host} per HTTPS auf Port 8081 weiterleiten (gleicher Reverse-Proxy wie der Store).\n\
             3. Issuer in fsip-serverd.toml: {issuer}\n\
             4. Das Demo-Konto demo/demo aus der Vorlage löschen.\n"
        ),
        Lang::En => format!(
            "Keycloak for FSIP\n=================\n\n\
             1. Start Keycloak (Docker) and import the realm:\n\n\
             docker run -d --name keycloak -p 8081:8080 \\\n  \
             -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=<strong-password> \\\n  \
             -e KC_HOSTNAME={host} -e KC_PROXY_HEADERS=xforwarded -e KC_HTTP_ENABLED=true \\\n  \
             -v \"$PWD/fsip-realm.json:/opt/keycloak/data/import/fsip-realm.json:ro\" \\\n  \
             quay.io/keycloak/keycloak:26.4 start --import-realm\n\n\
             2. Proxy {host} via HTTPS to port 8081 (same reverse proxy as the store).\n\
             3. Issuer in fsip-serverd.toml: {issuer}\n\
             4. Delete the demo account demo/demo from the template.\n"
        ),
    }
}

/// Writes `keycloak/fsip-realm.json` and `keycloak/README.txt` (German: `LIESMICH.txt`) next to the configuration.
pub fn write(dir: &Path, public_url: &str, issuer: &str, lang: Lang) -> std::io::Result<PathBuf> {
    let d = dir.join("keycloak");
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("fsip-realm.json"), realm(public_url))?;
    std::fs::write(
        d.join(lang.t("LIESMICH.txt", "README.txt")),
        readme(issuer, lang),
    )?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realm_gets_the_target() {
        let r = realm("https://store.example.de");
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert!(r.contains("\"https://store.example.de\""));
        assert!(!r.contains("http://localhost:8080"));
        assert_eq!(v["realm"], "fsip");
    }
}
