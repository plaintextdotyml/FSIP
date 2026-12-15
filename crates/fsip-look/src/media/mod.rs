//! Media checks (3): hash, size, kind by content, limits before decoding,
//! full decoding with memory-safe parsers, rebuild, poster,
//! flash check. The UI only gets the newly created files.

pub mod font;
pub mod image;
pub mod vector;
pub mod video;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::AssetDecl;
use crate::msg::Message;

/// Checked, rebuilt file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prepared {
    /// Kind of the created file (`image/png`, `video/webm`, `application/vnd.fsip.vector+json`).
    pub mime: String,
    /// Bytes of the created file (video: unchanged, only checked).
    #[serde(skip)]
    pub data: Vec<u8>,
    /// Poster (PNG) for animated images.
    #[serde(skip)]
    pub still: Option<Vec<u8>>,
    /// 5th and 95th percentile of luminance (for the contrast decision).
    pub luma: Option<[f64; 2]>,
    /// Highest pixel opacity (patterns with transparency).
    pub alpha_max: f64,
    /// Show only as a still image (flashes).
    pub flash_blocked: bool,
    /// Width and height.
    pub size: Option<[u32; 2]>,
    /// Luminance in cells (still images up to 1024 px).
    #[serde(skip)]
    pub grid: Option<image::LumaGrid>,
    /// Notices.
    pub messages: Vec<Message>,
}

impl Prepared {
    fn new(mime: &str, data: Vec<u8>) -> Self {
        Self {
            mime: mime.to_owned(),
            data,
            still: None,
            luma: None,
            alpha_max: 1.0,
            flash_blocked: false,
            size: None,
            grid: None,
            messages: Vec::new(),
        }
    }
}

/// `sha256:<hex>` of a file.
pub fn hash_of(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

/// File kind by content (first bytes), never by extension or header.
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.len() > 12 && b.get(0..4) == Some(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else if b.starts_with(b"wOF2") {
        Some("font/woff2")
    } else if b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("video/webm")
    } else if b.get(4..8) == Some(b"ftyp") {
        Some("video/mp4")
    } else if b.len() > 12
        && b.get(4..12)
            .is_some_and(|x| x.starts_with(b"ftypavif") || x.starts_with(b"ftypheic"))
    {
        Some("image/avif")
    } else if b
        .iter()
        .take(256)
        .copied()
        .skip_while(u8::is_ascii_whitespace)
        .take(4)
        .eq(b"<svg".iter().copied())
        || b.starts_with(b"<?xml")
    {
        Some("image/svg+xml")
    } else if b.iter().copied().find(|c| !c.is_ascii_whitespace()) == Some(b'{') {
        Some("application/json")
    } else {
        None
    }
}

fn mismatch(key: &str, text: String) -> Message {
    Message::error("look.asset.mismatch", &format!("/assets/{key}"), text).with("key", key)
}

/// Checks a file against its entry in `assets` and rebuilds it.
/// `bytes` are the fetched bytes (video: one rendition, `rendition` its index).
pub fn check_asset(
    key: &str,
    decl: &AssetDecl,
    bytes: &[u8],
    rendition: usize,
) -> Result<Prepared, Vec<Message>> {
    let (want_hash, want_bytes, want_mime) = if decl.kind == "video" {
        let Some(r) = decl.renditions.get(rendition) else {
            return Err(vec![mismatch(
                key,
                format!("{key}: the rendition is missing."),
            )]);
        };
        (r.hash.as_str(), r.bytes, r.mime.as_str())
    } else {
        (decl.hash.as_str(), decl.bytes, decl.mime.as_str())
    };
    if bytes.len() as u64 != want_bytes {
        return Err(vec![mismatch(
            key,
            format!(
                "{key}: the file has {} bytes, the look says {want_bytes}.",
                bytes.len()
            ),
        )]);
    }
    if hash_of(bytes) != want_hash {
        return Err(vec![mismatch(
            key,
            format!("{key}: the file does not match its hash."),
        )]);
    }
    let found = sniff(bytes);
    let expect = if want_mime == "image/apng" {
        "image/png"
    } else {
        want_mime
    };
    let vector = decl.kind == "vector" && found == Some("application/json");
    if found != Some(expect) && !vector {
        let f = found.unwrap_or("unknown data");
        let text = if f == "image/svg+xml" {
            format!("{key}: SVG is not sent to clients. Import it as a vector or an image.")
        } else {
            format!("{key}: the file is {f}, the look says {want_mime}.")
        };
        return Err(vec![
            Message::error(
                if f == "image/svg+xml" {
                    "look.asset.format"
                } else {
                    "look.asset.mismatch"
                },
                &format!("/assets/{key}"),
                text,
            )
            .with("key", key),
        ]);
    }
    match decl.kind.as_str() {
        "image" | "pattern" => image::still(key, decl, bytes),
        "anim" => image::anim(key, decl, bytes),
        "video" => video::check(key, decl, rendition, bytes),
        "font" => font::check(key, decl, bytes),
        "vector" => vector::check(key, bytes),
        _ => Err(vec![Message::error(
            "look.asset.format",
            &format!("/assets/{key}"),
            format!("{key}: this kind of file is not supported."),
        )]),
    }
}

/// Details a tool reads from a file for the entry in `assets`
/// (Studio "Add media", `fsip look`): kind, file kind, dimensions, frames, duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    /// Suggested kind (`image`, `anim`, `video`, `font`, `vector`).
    pub kind: String,
    /// File kind.
    pub mime: String,
    /// Hash.
    pub hash: String,
    /// Bytes.
    pub bytes: u64,
    /// Width.
    pub w: Option<u32>,
    /// Height.
    pub h: Option<u32>,
    /// Frames (animation).
    pub frames: Option<u32>,
    /// Duration ms.
    pub ms: Option<u64>,
    /// Frame rate (video).
    pub fps: Option<f64>,
    /// Codec (video).
    pub codec: Option<String>,
}

/// Reads the details of a file (without importing it). Errors as messages.
pub fn probe(bytes: &[u8]) -> Result<Probe, Message> {
    let refuse = |code: &str, text: &str| Message::error(code, "", text.to_owned());
    let mime = sniff(bytes).ok_or_else(|| {
        refuse(
            "look.asset.format",
            "This kind of file is not supported. Use PNG, JPEG, WebP, APNG, WebM, MP4 or WOFF2.",
        )
    })?;
    let mut p = Probe {
        kind: String::new(),
        mime: mime.to_owned(),
        hash: hash_of(bytes),
        bytes: bytes.len() as u64,
        w: None,
        h: None,
        frames: None,
        ms: None,
        fps: None,
        codec: None,
    };
    match mime {
        "image/png" | "image/webp" | "image/jpeg" => {
            let (w, h, n) = image::header_size(bytes)
                .ok_or_else(|| refuse("look.asset.broken", "The image cannot be read."))?;
            p.w = Some(w);
            p.h = Some(h);
            if n > 1 {
                if n > crate::limits::ANIM_FRAMES
                    || w > crate::limits::ANIM_SIDE
                    || h > crate::limits::ANIM_SIDE
                {
                    return Err(refuse(
                        "look.asset.limit",
                        "Animated images have at most 150 frames of 1024 × 1024.",
                    ));
                }
                p.kind = "anim".into();
                p.frames = Some(n);
                p.ms =
                    Some(image::anim_duration(bytes).ok_or_else(|| {
                        refuse("look.asset.broken", "The animation cannot be read.")
                    })?);
            } else {
                p.kind = "image".into();
            }
        }
        "video/webm" | "video/mp4" => {
            let info = if mime == "video/webm" {
                video::read_webm(bytes)
            } else {
                video::read_mp4(bytes)
            };
            let info = info.map_err(|e| match e {
                video::Refusal::Audio => refuse(
                    "look.video.audio",
                    "Videos in a look have no sound. Remove the audio track.",
                ),
                video::Refusal::Format(why) => refuse(
                    "look.video.format",
                    &format!("The video cannot be used ({why})."),
                ),
            })?;
            p.kind = "video".into();
            p.w = Some(info.w);
            p.h = Some(info.h);
            p.ms = Some(info.ms);
            p.fps = info.fps;
            p.codec = Some(info.codec);
        }
        "font/woff2" => p.kind = "font".into(),
        "application/json" => {
            vector::parse(bytes).map_err(|why| {
                refuse(
                    "look.asset.broken",
                    &format!("The vector cannot be read ({why})."),
                )
            })?;
            p.kind = "vector".into();
            p.mime = "application/vnd.fsip.vector+json".into();
        }
        "image/svg+xml" => {
            return Err(refuse(
                "look.asset.format",
                "SVG is not sent to clients. Import it as a vector or an image.",
            ));
        }
        _ => {
            return Err(refuse(
                "look.asset.format",
                "This kind of file is not supported. Use PNG, JPEG, WebP, APNG, WebM, MP4 or WOFF2.",
            ));
        }
    }
    Ok(p)
}
