//! AWS Signature Version 4 for S3-compatible storage (AWS, MinIO, Ceph, R2,
//! Hetzner, Wasabi …): signed requests and presigned URLs.
//!
//! Deliberately small: only what the server needs (`GET`, `HEAD`, `PUT`). Checked against
//! the examples from the AWS documentation (tests below).

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

/// Hash of an empty body.
pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// The body is not signed (presigned URLs, streaming).
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// Credentials.
pub struct Credentials {
    /// Access-Key-ID.
    pub access_key_id: String,
    /// Secret key.
    pub secret_access_key: Zeroizing<String>,
    /// Session token (temporary credentials, e.g. IRSA/Workload Identity).
    pub session_token: Option<Zeroizing<String>>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("access_key_id", &self.access_key_id)
            .finish_non_exhaustive()
    }
}

/// Time of the signature (`20130524T000000Z`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmzDate(String);

impl AmzDate {
    /// Now.
    pub fn now() -> Self {
        Self::from_unix(time::OffsetDateTime::now_utc().unix_timestamp())
    }

    /// From Unix seconds.
    pub fn from_unix(t: i64) -> Self {
        let dt = time::OffsetDateTime::from_unix_timestamp(t)
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
        Self(format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            dt.year(),
            u8::from(dt.month()),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second()
        ))
    }

    /// `YYYYMMDDTHHMMSSZ`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn day(&self) -> &str {
        self.0.get(..8).unwrap_or_default()
    }
}

/// URI encoding per SigV4 (`/` is kept in paths).
pub fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    match HmacSha256::new_from_slice(key) {
        Ok(mut m) => {
            m.update(data.as_bytes());
            m.finalize().into_bytes().to_vec()
        }
        // HMAC accepts keys of any length.
        Err(_) => Vec::new(),
    }
}

/// A request to sign.
#[derive(Debug, Clone)]
pub struct Canonical<'a> {
    /// `GET`, `PUT`, `HEAD`.
    pub method: &'a str,
    /// Host (with port, if not the default).
    pub host: &'a str,
    /// Path, already encoded (`/bucket/key`).
    pub path: &'a str,
    /// Query parameters (unencoded).
    pub query: Vec<(String, String)>,
    /// Further signed headers (name lowercase, value), without `host`.
    pub headers: Vec<(String, String)>,
    /// SHA-256 of the body (hex) or [`UNSIGNED_PAYLOAD`].
    pub payload_hash: &'a str,
}

/// Region and service.
#[derive(Debug, Clone)]
pub struct Scope<'a> {
    /// Region, e.g. `eu-central-1` (MinIO: `us-east-1`).
    pub region: &'a str,
    /// Service (`s3`).
    pub service: &'a str,
}

impl Canonical<'_> {
    fn signed_headers(&self) -> (String, String) {
        let mut h: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
            .collect();
        h.push(("host".into(), self.host.to_owned()));
        h.sort();
        let canonical: String = h.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let names = h
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join(";");
        (canonical, names)
    }

    fn query_string(&self) -> String {
        let mut q: Vec<(String, String)> = self
            .query
            .iter()
            .map(|(k, v)| (uri_encode(k, false), uri_encode(v, false)))
            .collect();
        q.sort();
        q.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&")
    }

    fn request(&self) -> (String, String) {
        let (headers, names) = self.signed_headers();
        let req = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            self.method,
            self.path,
            self.query_string(),
            headers,
            names,
            self.payload_hash
        );
        (req, names)
    }
}

fn signature(creds: &Credentials, scope: &Scope<'_>, date: &AmzDate, canonical: &str) -> String {
    let cred_scope = format!(
        "{}/{}/{}/aws4_request",
        date.day(),
        scope.region,
        scope.service
    );
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{cred_scope}\n{}",
        date.as_str(),
        hex::encode(Sha256::digest(canonical.as_bytes()))
    );
    let k = Zeroizing::new(format!("AWS4{}", creds.secret_access_key.as_str()));
    let k = hmac(k.as_bytes(), date.day());
    let k = hmac(&k, scope.region);
    let k = hmac(&k, scope.service);
    let k = hmac(&k, "aws4_request");
    hex::encode(hmac(&k, &to_sign))
}

/// `Authorization` header. `req.headers` must already contain `x-amz-date` and
/// `x-amz-content-sha256` (and `x-amz-security-token` if needed).
pub fn authorization(
    creds: &Credentials,
    scope: &Scope<'_>,
    date: &AmzDate,
    req: &Canonical<'_>,
) -> String {
    let (canonical, names) = req.request();
    let sig = signature(creds, scope, date, &canonical);
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{}/{}/{}/aws4_request,SignedHeaders={names},Signature={sig}",
        creds.access_key_id,
        date.day(),
        scope.region,
        scope.service
    )
}

/// Presigned URL: `scheme://host/path?X-Amz-…&X-Amz-Signature=…`.
pub fn presign(
    creds: &Credentials,
    scope: &Scope<'_>,
    date: &AmzDate,
    scheme: &str,
    req: &Canonical<'_>,
    expires_secs: u64,
) -> String {
    let mut q = req.query.clone();
    q.push(("X-Amz-Algorithm".into(), "AWS4-HMAC-SHA256".into()));
    q.push((
        "X-Amz-Credential".into(),
        format!(
            "{}/{}/{}/{}/aws4_request",
            creds.access_key_id,
            date.day(),
            scope.region,
            scope.service
        ),
    ));
    q.push(("X-Amz-Date".into(), date.as_str().to_owned()));
    q.push(("X-Amz-Expires".into(), expires_secs.to_string()));
    if let Some(t) = &creds.session_token {
        q.push(("X-Amz-Security-Token".into(), t.to_string()));
    }
    let signed = Canonical {
        query: q,
        payload_hash: UNSIGNED_PAYLOAD,
        ..req.clone()
    };
    let (_, names) = signed.signed_headers();
    let mut with_names = signed.clone();
    with_names.query.push(("X-Amz-SignedHeaders".into(), names));
    let (canonical, _) = with_names.request();
    let sig = signature(creds, scope, date, &canonical);
    format!(
        "{scheme}://{}{}?{}&X-Amz-Signature={sig}",
        req.host,
        req.path,
        with_names.query_string()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds() -> Credentials {
        Credentials {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: Zeroizing::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into()),
            session_token: None,
        }
    }

    const SCOPE: Scope<'static> = Scope {
        region: "us-east-1",
        service: "s3",
    };

    /// AWS documentation "Signature Calculations for the Authorization Header",
    /// example GET Object with Range.
    #[test]
    fn aws_example_get_object() {
        let date = AmzDate("20130524T000000Z".into());
        let req = Canonical {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com",
            path: "/test.txt",
            query: vec![],
            headers: vec![
                ("range".into(), "bytes=0-9".into()),
                ("x-amz-content-sha256".into(), EMPTY_SHA256.into()),
                ("x-amz-date".into(), date.as_str().into()),
            ],
            payload_hash: EMPTY_SHA256,
        };
        let auth = authorization(&creds(), &SCOPE, &date, &req);
        assert!(
            auth.ends_with(
                "SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,\
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
            ),
            "{auth}"
        );
    }

    /// AWS documentation "Authenticating Requests: Using Query Parameters".
    #[test]
    fn aws_example_presigned() {
        let date = AmzDate("20130524T000000Z".into());
        let req = Canonical {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com",
            path: "/test.txt",
            query: vec![],
            headers: vec![],
            payload_hash: UNSIGNED_PAYLOAD,
        };
        let url = presign(&creds(), &SCOPE, &date, "https", &req, 86_400);
        assert!(url.starts_with("https://examplebucket.s3.amazonaws.com/test.txt?"));
        assert!(
            url.ends_with(
                "X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
            ),
            "{url}"
        );
    }

    #[test]
    fn date_and_encoding() {
        assert_eq!(
            AmzDate::from_unix(1_369_353_600).as_str(),
            "20130524T000000Z"
        );
        assert_eq!(uri_encode("a b/ä~", true), "a%20b/%C3%A4~");
        assert_eq!(uri_encode("a/b", false), "a%2Fb");
        let c = creds();
        assert!(!format!("{c:?}").contains("EXAMPLEKEY"));
    }
}
