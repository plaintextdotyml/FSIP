//! Settings from environment variables (12-factor).
//!
//! Every setting of the file can be set with `FSIP_<KEY>`; sections
//! are separated with a double underscore:
//!
//! | File | Environment |
//! | --- | --- |
//! | `public_url` | `FSIP_PUBLIC_URL` |
//! | `[auth] issuer` | `FSIP_AUTH__ISSUER` |
//! | `[state] postgres_url_file` | `FSIP_STATE__POSTGRES_URL_FILE` |
//! | `[proxy] trusted` | `FSIP_PROXY__TRUSTED='["10.0.0.0/8"]'` |
//!
//! Values: `true`/`false` → boolean, integers → number, `[…]` → list
//! (TOML notation), everything else → text. The environment wins over the file.
//! Unknown `FSIP_` variables are an error (typos stand out); [`RESERVED`] and
//! everything with `FSIP_TEST_` are not part of the configuration.
//! Additionally `PORT` (Cloud Run, Heroku …) sets `listen = "0.0.0.0:$PORT"`
//! if `listen` is not set anywhere.

use toml::{Table, Value};

/// Variables with `FSIP_` that are not settings.
pub const RESERVED: &[&str] = &[
    "FSIP_LOG",
    "FSIP_LOG_FORMAT",
    "FSIP_SERVERD_CONFIG",
    "FSIP_SERVERD_PASSPHRASE",
    "FSIP_CONFIG",
    "FSIP_LANG",
];

/// Prefix.
pub const PREFIX: &str = "FSIP_";

fn value(raw: &str) -> Value {
    match raw {
        "true" => return Value::Boolean(true),
        "false" => return Value::Boolean(false),
        _ => {}
    }
    if let Ok(i) = raw.parse::<i64>() {
        return Value::Integer(i);
    }
    if raw.trim_start().starts_with('[') {
        if let Ok(t) = toml::from_str::<Table>(&format!("v = {raw}")) {
            if let Some(v) = t.get("v") {
                return v.clone();
            }
        }
    }
    Value::String(raw.to_owned())
}

/// Path of a variable (`FSIP_AUTH__ISSUER` → `["auth", "issuer"]`), `None` for
/// foreign or reserved variables.
pub fn key_path(name: &str, passphrase_env: &str) -> Option<Vec<String>> {
    let rest = name.strip_prefix(PREFIX)?;
    if RESERVED.contains(&name) || name == passphrase_env || rest.starts_with("TEST_") {
        return None;
    }
    let parts: Vec<String> = rest.split("__").map(str::to_ascii_lowercase).collect();
    parts.iter().all(|p| !p.is_empty()).then_some(parts)
}

/// Puts variables over `table`. Returns the names of the variables used
/// (for error messages).
pub fn overlay<I>(table: &mut Table, vars: I, passphrase_env: &str) -> Result<Vec<String>, String>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut used = Vec::new();
    let mut port = None;
    for (name, raw) in vars {
        if name == "PORT" {
            port = raw.parse::<u16>().ok();
            continue;
        }
        let Some(path) = key_path(&name, passphrase_env) else {
            continue;
        };
        let Some((last, sections)) = path.split_last() else {
            continue;
        };
        let mut cur = &mut *table;
        for s in sections {
            let entry = cur
                .entry(s.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            cur = match entry {
                Value::Table(t) => t,
                _ => return Err(format!("{name}: {s} is not a section")),
            };
        }
        cur.insert(last.clone(), value(&raw));
        used.push(name);
    }
    if let Some(p) = port {
        table
            .entry("listen")
            .or_insert_with(|| Value::String(format!("0.0.0.0:{p}")));
    }
    Ok(used)
}

/// Adds the variable to a serde error message if an unknown
/// key came from the environment.
pub fn explain(err: &str, used: &[String]) -> Option<String> {
    let field = err.split("unknown field `").nth(1)?.split('`').next()?;
    let var = used.iter().find(|v| {
        v.to_ascii_lowercase()
            .ends_with(&field.to_ascii_lowercase())
    })?;
    Some(format!(
        "environment variable {var}: unknown setting `{field}` (typo? sections with a \
         double underscore, e.g. FSIP_AUTH__ISSUER)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn overrides_and_converts() {
        let mut t: Table =
            toml::from_str("public_url = \"https://a\"\n[auth]\nissuer = \"x\"").unwrap();
        let used = overlay(
            &mut t,
            vars(&[
                ("FSIP_PUBLIC_URL", "https://b"),
                ("FSIP_AUTH__ISSUER", "https://idp"),
                ("FSIP_AUTH__DISCOVERY", "false"),
                ("FSIP_PROXY__TRUSTED", "[\"10.0.0.0/8\", \"::1\"]"),
                ("FSIP_SHUTDOWN__DRAIN_SECS", "3"),
                ("FSIP_LOG", "debug"),
                ("FSIP_TEST_REDIS_URL", "x"),
                ("FSIP_SERVERD_PASSPHRASE", "secret"),
                ("HOME", "/root"),
                ("PORT", "8081"),
            ]),
            "FSIP_SERVERD_PASSPHRASE",
        )
        .unwrap();
        assert_eq!(used.len(), 5);
        assert_eq!(t["public_url"].as_str(), Some("https://b"));
        assert_eq!(t["auth"]["issuer"].as_str(), Some("https://idp"));
        assert_eq!(t["auth"]["discovery"].as_bool(), Some(false));
        assert_eq!(t["proxy"]["trusted"].as_array().unwrap().len(), 2);
        assert_eq!(t["shutdown"]["drain_secs"].as_integer(), Some(3));
        assert_eq!(t["listen"].as_str(), Some("0.0.0.0:8081"));
        let mut bad: Table = toml::from_str("public_url = \"x\"").unwrap();
        assert!(overlay(&mut bad, vars(&[("FSIP_PUBLIC_URL__X", "1")]), "P").is_err());
        let msg = explain(
            "unknown field `isuer`, expected …",
            &["FSIP_AUTH__ISUER".into()],
        );
        assert!(msg.unwrap().contains("FSIP_AUTH__ISUER"));
    }
}
