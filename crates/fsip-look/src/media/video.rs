//! Hero video (3.3): own memory-safe reader for the WebM (EBML)
//! and MP4 (ISO BMFF) containers. Checks the structure against an allow list, exactly one
//! video track, no audio, text, data or attachment tracks, no encryption,
//! no external references, codec, dimensions, duration, frame rate. Nothing is decoded.

use crate::limits as L;
use crate::model::AssetDecl;
use crate::msg::Message;

use super::Prepared;

/// Result of reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoInfo {
    /// Container (`webm`, `mp4`).
    pub container: String,
    /// Codec (`vp9`, `av1`, `h264`).
    pub codec: String,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// Duration ms.
    pub ms: u64,
    /// Frame rate, if known.
    pub fps: Option<f64>,
}

/// Reason for a rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Audio track.
    Audio,
    /// Broken or not allowed, with a reason.
    Format(String),
}

fn fmt_err(s: &str) -> Refusal {
    Refusal::Format(s.to_owned())
}

struct Rd<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Rd<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.pos)?;
        self.pos += 1;
        Some(v)
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.b.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn left(&self) -> usize {
        self.b.len().saturating_sub(self.pos)
    }
}

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |a, x| (a << 8) | u64::from(*x))
}

// ---------------------------------------------------------------- WebM

/// Reads an element ID (with length marker).
fn ebml_id(r: &mut Rd<'_>) -> Option<u32> {
    let first = r.u8()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let mut v = u32::from(first);
    for _ in 1..len {
        v = (v << 8) | u32::from(r.u8()?);
    }
    Some(v)
}

/// Size (without length marker); `None` in the inner option = unknown size.
fn ebml_size(r: &mut Rd<'_>) -> Option<Option<u64>> {
    let first = r.u8()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let mut v = u64::from(first & mask);
    let mut all_ones = (first & mask) == mask;
    for _ in 1..len {
        let b = r.u8()?;
        all_ones &= b == 0xFF;
        v = (v << 8) | u64::from(b);
    }
    Some(if all_ones { None } else { Some(v) })
}

#[derive(Default)]
struct WebmState {
    doc_webm: bool,
    tracks: Vec<(u64, String, u32, u32, Option<u64>)>, // (type, codec, w, h, default_duration_ns)
    timescale: u64,
    duration: Option<f64>,
    encrypted: bool,
}

const SEGMENT_CHILDREN: &[u32] = &[
    0x114D_9B74, // SeekHead
    0x1549_A966, // Info
    0x1654_AE6B, // Tracks
    0x1C53_BB6B, // Cues
    0x1F43_B675, // Cluster
    0x1254_C367, // Tags
    0xEC,        // Void
    0xBF,        // CRC-32
];

fn webm_elements(
    r: &mut Rd<'_>,
    end: usize,
    parent: u32,
    st: &mut WebmState,
    depth: u8,
) -> Result<(), Refusal> {
    if depth > 8 {
        return Err(fmt_err("nested too deeply"));
    }
    while r.pos < end {
        let id = ebml_id(r).ok_or_else(|| fmt_err("element id"))?;
        let size = ebml_size(r).ok_or_else(|| fmt_err("element size"))?;
        let body_end = match size {
            Some(s) => r
                .pos
                .checked_add(usize::try_from(s).map_err(|_| fmt_err("size"))?)
                .ok_or_else(|| fmt_err("size"))?,
            None if id == 0x1853_8067 => end,
            None => return Err(fmt_err("unknown size")),
        };
        if body_end > end {
            return Err(fmt_err("element longer than its parent"));
        }
        let body =
            r.b.get(r.pos..body_end)
                .ok_or_else(|| fmt_err("truncated"))?;
        let sub = |r: &mut Rd<'_>, st: &mut WebmState| -> Result<(), Refusal> {
            webm_elements(r, body_end, id, st, depth + 1)
        };
        match (parent, id) {
            (0, 0x1A45_DFA3) => sub(r, st)?, // EBML header
            (0x1A45_DFA3, 0x4282) => st.doc_webm = body == b"webm",
            (0x1A45_DFA3, _) => r.pos = body_end,
            (0, 0x1853_8067) => sub(r, st)?, // Segment
            (0x1853_8067, 0x1941_A469) => return Err(fmt_err("attachments")),
            (0x1853_8067, 0x1043_A770) => return Err(fmt_err("chapters")),
            (0x1853_8067, x) if SEGMENT_CHILDREN.contains(&x) => {
                if x == 0x1549_A966 || x == 0x1654_AE6B {
                    sub(r, st)?;
                } else {
                    r.pos = body_end;
                }
            }
            (0x1853_8067, _) => return Err(fmt_err("element outside the allowed list")),
            (0x1549_A966, 0x2A_D7B1) => st.timescale = be(body),
            (0x1549_A966, 0x4489) => {
                st.duration = match body.len() {
                    4 => Some(f64::from(f32::from_bits(be(body) as u32))),
                    8 => Some(f64::from_bits(be(body))),
                    _ => return Err(fmt_err("duration")),
                }
            }
            (0x1549_A966, _) => r.pos = body_end,
            (0x1654_AE6B, 0xAE) => {
                st.tracks.push((0, String::new(), 0, 0, None));
                sub(r, st)?;
            }
            (0x1654_AE6B, 0xEC | 0xBF) => r.pos = body_end,
            (0x1654_AE6B, _) => return Err(fmt_err("unexpected element in Tracks")),
            (0xAE, 0x83) => {
                if let Some(t) = st.tracks.last_mut() {
                    t.0 = be(body);
                }
            }
            (0xAE, 0x86) => {
                if let Some(t) = st.tracks.last_mut() {
                    t.1 = String::from_utf8_lossy(body).into_owned();
                }
            }
            (0xAE, 0x23_E383) => {
                if let Some(t) = st.tracks.last_mut() {
                    t.4 = Some(be(body));
                }
            }
            (0xAE, 0xE0) => sub(r, st)?,
            (0xAE, 0x6D80) => {
                // ContentEncodings: reject encryption (0x5035), compression too.
                st.encrypted = true;
                r.pos = body_end;
            }
            (0xAE, 0xE1) => return Err(Refusal::Audio),
            (0xAE, _) => r.pos = body_end,
            (0xE0, 0xB0) => {
                if let Some(t) = st.tracks.last_mut() {
                    t.2 = u32::try_from(be(body)).unwrap_or(u32::MAX);
                }
            }
            (0xE0, 0xBA) => {
                if let Some(t) = st.tracks.last_mut() {
                    t.3 = u32::try_from(be(body)).unwrap_or(u32::MAX);
                }
            }
            (0xE0, _) => r.pos = body_end,
            (0, 0xEC) => r.pos = body_end,
            (0, _) => return Err(fmt_err("data outside the segment")),
            _ => r.pos = body_end,
        }
        r.pos = body_end;
    }
    Ok(())
}

/// Reads a WebM file.
pub fn read_webm(b: &[u8]) -> Result<VideoInfo, Refusal> {
    let mut st = WebmState {
        timescale: 1_000_000,
        ..WebmState::default()
    };
    let mut r = Rd { b, pos: 0 };
    webm_elements(&mut r, b.len(), 0, &mut st, 0)?;
    if !st.doc_webm {
        return Err(fmt_err("not a WebM file"));
    }
    if st.encrypted {
        return Err(fmt_err("encrypted or encoded track"));
    }
    if st.tracks.iter().any(|t| t.0 == 2) {
        return Err(Refusal::Audio);
    }
    if st.tracks.len() != 1 {
        return Err(fmt_err("a video has exactly one track"));
    }
    let Some(t) = st.tracks.first() else {
        return Err(fmt_err("no track"));
    };
    if t.0 != 1 {
        return Err(fmt_err("the track is not a video track"));
    }
    let codec = match t.1.as_str() {
        "V_VP9" => "vp9",
        "V_AV1" => "av1",
        other => return Err(Refusal::Format(format!("codec {other}"))),
    };
    let ms = st
        .duration
        .map(|d| (d * st.timescale as f64 / 1_000_000.0).round().max(0.0) as u64)
        .ok_or_else(|| fmt_err("duration missing"))?;
    Ok(VideoInfo {
        container: "webm".into(),
        codec: codec.into(),
        w: t.2,
        h: t.3,
        ms,
        fps: t.4.filter(|d| *d > 0).map(|d| 1e9 / d as f64),
    })
}

// ---------------------------------------------------------------- MP4

#[derive(Default)]
struct Mp4State {
    traks: u32,
    handlers: Vec<[u8; 4]>,
    codec: Option<String>,
    w: u32,
    h: u32,
    timescale: u64,
    duration: u64,
    samples: u64,
    moov: bool,
    mdat: bool,
}

const CONTAINERS: &[&[u8; 4]] = &[
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"dinf", b"edts",
];

fn mp4_boxes(
    r: &mut Rd<'_>,
    end: usize,
    parent: [u8; 4],
    st: &mut Mp4State,
    depth: u8,
) -> Result<(), Refusal> {
    if depth > 10 {
        return Err(fmt_err("nested too deeply"));
    }
    while r.pos < end {
        let start = r.pos;
        let size = be(r.take(4).ok_or_else(|| fmt_err("box size"))?);
        let typ: [u8; 4] = r
            .take(4)
            .and_then(|t| t.try_into().ok())
            .ok_or_else(|| fmt_err("box type"))?;
        let size = match size {
            0 => (end - start) as u64,
            1 => be(r.take(8).ok_or_else(|| fmt_err("box size"))?),
            s => s,
        };
        let box_end = start
            .checked_add(usize::try_from(size).map_err(|_| fmt_err("size"))?)
            .ok_or_else(|| fmt_err("size"))?;
        if box_end > end || box_end < r.pos {
            return Err(fmt_err("box longer than its parent"));
        }
        let body =
            r.b.get(r.pos..box_end)
                .ok_or_else(|| fmt_err("truncated"))?;
        let t = &typ;
        let allowed: bool = match &parent {
            b"\0\0\0\0" => matches!(t, b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide"),
            b"moov" => matches!(t, b"mvhd" | b"trak" | b"udta" | b"iods" | b"free"),
            b"trak" => matches!(t, b"tkhd" | b"mdia" | b"edts" | b"udta"),
            b"edts" => t == b"elst",
            b"mdia" => matches!(t, b"mdhd" | b"hdlr" | b"minf"),
            b"minf" => matches!(t, b"vmhd" | b"dinf" | b"stbl" | b"smhd"),
            b"dinf" => t == b"dref",
            b"stbl" => matches!(
                t,
                b"stsd"
                    | b"stts"
                    | b"stss"
                    | b"ctts"
                    | b"stsc"
                    | b"stsz"
                    | b"stz2"
                    | b"stco"
                    | b"co64"
                    | b"sgpd"
                    | b"sbgp"
                    | b"sdtp"
                    | b"cslg"
            ),
            _ => true,
        };
        if t == b"moof" || t == b"mvex" || t == b"mfra" {
            return Err(fmt_err("fragmented file"));
        }
        if !allowed {
            return Err(Refusal::Format(format!(
                "box {} outside the allowed list",
                String::from_utf8_lossy(t)
            )));
        }
        let mut body_r = Rd { b: body, pos: 0 };
        match t {
            b"moov" => st.moov = true,
            b"mdat" => st.mdat = true,
            b"trak" => st.traks += 1,
            b"hdlr" => {
                let h = body.get(8..12).ok_or_else(|| fmt_err("hdlr"))?;
                let mut hh = [0u8; 4];
                hh.copy_from_slice(h);
                st.handlers.push(hh);
            }
            b"tkhd" => {
                let v = body.first().copied().unwrap_or(0);
                let off = if v == 1 { 88 } else { 76 };
                let w = be(body.get(off..off + 4).ok_or_else(|| fmt_err("tkhd"))?) >> 16;
                let h = be(body.get(off + 4..off + 8).ok_or_else(|| fmt_err("tkhd"))?) >> 16;
                st.w = u32::try_from(w).unwrap_or(u32::MAX);
                st.h = u32::try_from(h).unwrap_or(u32::MAX);
            }
            b"mdhd" => {
                let v = body.first().copied().unwrap_or(0);
                let (ts, du) = if v == 1 {
                    (body.get(20..24), body.get(24..32))
                } else {
                    (body.get(12..16), body.get(16..20))
                };
                st.timescale = be(ts.ok_or_else(|| fmt_err("mdhd"))?);
                st.duration = be(du.ok_or_else(|| fmt_err("mdhd"))?);
            }
            b"dref" => {
                // Every entry MUST be self-contained (flag 1); otherwise external references.
                let n = be(body.get(4..8).ok_or_else(|| fmt_err("dref"))?);
                let mut p = 8usize;
                for _ in 0..n.min(16) {
                    let sz =
                        usize::try_from(be(body.get(p..p + 4).ok_or_else(|| fmt_err("dref"))?))
                            .map_err(|_| fmt_err("dref"))?;
                    let flags = be(body.get(p + 9..p + 12).ok_or_else(|| fmt_err("dref"))?);
                    if flags & 1 == 0 {
                        return Err(fmt_err("external data reference"));
                    }
                    p = p.checked_add(sz.max(12)).ok_or_else(|| fmt_err("dref"))?;
                }
            }
            b"stsd" => {
                let fourcc = body.get(12..16).ok_or_else(|| fmt_err("stsd"))?;
                st.codec = Some(match fourcc {
                    b"avc1" | b"avc3" => "h264".into(),
                    b"av01" => "av1".into(),
                    b"vp09" => "vp9".into(),
                    b"encv" => return Err(fmt_err("encrypted track")),
                    b"mp4a" | b"Opus" | b"ac-3" => return Err(Refusal::Audio),
                    other => {
                        return Err(Refusal::Format(format!(
                            "codec {}",
                            String::from_utf8_lossy(other)
                        )));
                    }
                });
            }
            b"stsz" => {
                st.samples = be(body.get(8..12).ok_or_else(|| fmt_err("stsz"))?);
            }
            _ => {}
        }
        if CONTAINERS.contains(&t) {
            let len = body.len();
            mp4_boxes(&mut body_r, len, typ, st, depth + 1)?;
        }
        r.pos = box_end;
    }
    Ok(())
}

/// Reads an MP4 file.
pub fn read_mp4(b: &[u8]) -> Result<VideoInfo, Refusal> {
    let mut st = Mp4State::default();
    let mut r = Rd { b, pos: 0 };
    mp4_boxes(&mut r, b.len(), *b"\0\0\0\0", &mut st, 0)?;
    if r.left() > 0 {
        return Err(fmt_err("trailing data"));
    }
    if !st.moov || !st.mdat {
        return Err(fmt_err("moov or mdat missing"));
    }
    if st.handlers.iter().any(|h| h == b"soun") {
        return Err(Refusal::Audio);
    }
    if st.traks != 1 || st.handlers.len() != 1 || st.handlers.first() != Some(b"vide") {
        return Err(fmt_err("a video has exactly one video track"));
    }
    if st.timescale == 0 {
        return Err(fmt_err("timescale"));
    }
    let ms = st.duration.saturating_mul(1000) / st.timescale;
    Ok(VideoInfo {
        container: "mp4".into(),
        codec: st.codec.unwrap_or_default(),
        w: st.w,
        h: st.h,
        ms,
        fps: (ms > 0 && st.samples > 0).then(|| st.samples as f64 * 1000.0 / ms as f64),
    })
}

/// Checks one rendition of a video against its entry.
pub fn check(
    key: &str,
    decl: &AssetDecl,
    rendition: usize,
    bytes: &[u8],
) -> Result<Prepared, Vec<Message>> {
    let p = format!("/assets/{key}");
    let r = decl.renditions.get(rendition);
    let info = match r.map(|r| r.mime.as_str()) {
        Some("video/webm") => read_webm(bytes),
        Some("video/mp4") => read_mp4(bytes),
        _ => Err(fmt_err("container")),
    };
    let info = match info {
        Ok(i) => i,
        Err(Refusal::Audio) => {
            return Err(vec![
                Message::error(
                    "look.video.audio",
                    &p,
                    format!("{key}: videos in a look have no sound. Remove the audio track."),
                )
                .with("key", key),
            ]);
        }
        Err(Refusal::Format(why)) => {
            return Err(vec![
                Message::error(
                    "look.video.format",
                    &p,
                    format!("{key}: the video cannot be used ({why})."),
                )
                .with("key", key)
                .with("reason", why),
            ]);
        }
    };
    let mut errs = Vec::new();
    if r.is_some_and(|r| r.codec != info.codec) {
        errs.push(format!(
            "the codec is {}, the look says {}",
            info.codec,
            r.map_or("", |r| r.codec.as_str())
        ));
    }
    if decl.w != Some(info.w) || decl.h != Some(info.h) {
        errs.push(format!(
            "the video is {} × {}, the look says {} × {}",
            info.w,
            info.h,
            decl.w.unwrap_or(0),
            decl.h.unwrap_or(0)
        ));
    }
    if info.w > L::VIDEO_W || info.h > L::VIDEO_H || info.ms > L::VIDEO_MS {
        errs.push("a video is at most 1920 × 1080 and 20 s".into());
    }
    if decl.ms.is_some_and(|ms| ms.abs_diff(info.ms) > 250) {
        errs.push(format!(
            "the video lasts {} ms, the look says {} ms",
            info.ms,
            decl.ms.unwrap_or(0)
        ));
    }
    if let Some(fps) = info.fps {
        if fps > L::VIDEO_FPS + 0.5 {
            errs.push(format!("{fps:.0} frames per second; the limit is 30"));
        }
    }
    if info.ms > 0 && (bytes.len() as u64) * 8 * 1000 / info.ms > L::VIDEO_BITRATE {
        errs.push("the data rate is above 6 Mbit/s".into());
    }
    if !errs.is_empty() {
        return Err(vec![
            Message::error(
                "look.asset.mismatch",
                &p,
                format!("{key}: {}.", errs.join("; ")),
            )
            .with("key", key),
        ]);
    }
    Ok(Prepared {
        grid: None,
        mime: r.map_or("video/webm", |r| r.mime.as_str()).to_owned(),
        data: bytes.to_vec(),
        still: None,
        luma: None,
        alpha_max: 1.0,
        flash_blocked: false,
        size: Some([info.w, info.h]),
        messages: Vec::new(),
    })
}
