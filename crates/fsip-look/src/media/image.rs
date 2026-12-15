//! Raster images, patterns and animated images (3.2): dimensions from the headers before
//! decoding, full decoding, rebuild as PNG (animated: APNG with
//! full frames), poster, luminance percentiles, flash check.

use std::io::Cursor;

use crate::flash::{self, Sample};
use crate::limits as L;
use crate::model::AssetDecl;
use crate::msg::Message;

use super::Prepared;

/// Memory limit for one decode.
const MEM: usize = 160 * 1024 * 1024;

fn path(key: &str) -> String {
    format!("/assets/{key}")
}

fn broken(key: &str, why: &str) -> Vec<Message> {
    vec![
        Message::error(
            "look.asset.broken",
            &path(key),
            format!("{key}: the file cannot be read ({why})."),
        )
        .with("key", key),
    ]
}

fn mismatch(key: &str, text: String) -> Vec<Message> {
    vec![Message::error("look.asset.mismatch", &path(key), text).with("key", key)]
}

fn limit(key: &str, text: String) -> Vec<Message> {
    vec![Message::error("look.asset.limit", &path(key), text).with("key", key)]
}

/// Decoded RGBA image.
pub struct Rgba {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// Pixel.
    pub px: Vec<u8>,
}

/// Dimensions from the headers (without decoding): (width, height, frames).
pub fn header_size(bytes: &[u8]) -> Option<(u32, u32, u32)> {
    match super::sniff(bytes)? {
        "image/png" => {
            let mut d =
                png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MEM });
            d.set_ignore_text_chunk(true);
            let r = d.read_info().ok()?;
            let i = r.info();
            Some((
                i.width,
                i.height,
                i.animation_control.map_or(1, |a| a.num_frames),
            ))
        }
        "image/webp" => {
            let d = image_webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
            let (w, h) = d.dimensions();
            Some((w, h, if d.is_animated() { d.num_frames() } else { 1 }))
        }
        "image/jpeg" => {
            let mut d = zune_jpeg::JpegDecoder::new(Cursor::new(bytes));
            d.decode_headers().ok()?;
            let i = d.info()?;
            Some((u32::from(i.width), u32::from(i.height), 1))
        }
        _ => None,
    }
}

fn to_rgba(color: png::ColorType, data: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let n = (w as usize).checked_mul(h as usize)?;
    let mut out = Vec::with_capacity(n.checked_mul(4)?);
    match color {
        png::ColorType::Rgba => out.extend_from_slice(data.get(..n * 4)?),
        png::ColorType::Rgb => {
            for p in data.get(..n * 3)?.chunks_exact(3) {
                out.extend_from_slice(p);
                out.push(255);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in data.get(..n * 2)?.chunks_exact(2) {
                let (g, a) = (p.first().copied()?, p.get(1).copied()?);
                out.extend_from_slice(&[g, g, g, a]);
            }
        }
        png::ColorType::Grayscale => {
            for g in data.get(..n)? {
                out.extend_from_slice(&[*g, *g, *g, 255]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    Some(out)
}

fn decode_png_still(key: &str, bytes: &[u8]) -> Result<Rgba, Vec<Message>> {
    let mut d = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MEM });
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    d.set_ignore_text_chunk(true);
    d.set_ignore_iccp_chunk(true);
    let mut r = d.read_info().map_err(|e| broken(key, &e.to_string()))?;
    if r.info().animation_control.is_some_and(|a| a.num_frames > 1) {
        return Err(vec![
            Message::error(
                "look.asset.format",
                &path(key),
                format!("{key}: the image is animated. Declare it with kind anim."),
            )
            .with("key", key),
        ]);
    }
    let size = r.output_buffer_size().ok_or_else(|| broken(key, "size"))?;
    let mut buf = vec![0u8; size];
    let out = r
        .next_frame(&mut buf)
        .map_err(|e| broken(key, &e.to_string()))?;
    let px = to_rgba(out.color_type, &buf, out.width, out.height)
        .ok_or_else(|| broken(key, "colour"))?;
    Ok(Rgba {
        w: out.width,
        h: out.height,
        px,
    })
}

fn decode_webp_still(key: &str, bytes: &[u8]) -> Result<Rgba, Vec<Message>> {
    let mut d = image_webp::WebPDecoder::new(Cursor::new(bytes))
        .map_err(|e| broken(key, &e.to_string()))?;
    d.set_memory_limit(MEM);
    if d.is_animated() {
        return Err(vec![
            Message::error(
                "look.asset.format",
                &path(key),
                format!("{key}: the image is animated. Declare it with kind anim."),
            )
            .with("key", key),
        ]);
    }
    let (w, h) = d.dimensions();
    let size = d.output_buffer_size().ok_or_else(|| broken(key, "size"))?;
    let mut buf = vec![0u8; size];
    d.read_image(&mut buf)
        .map_err(|e| broken(key, &e.to_string()))?;
    let color = if d.has_alpha() {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    let px = to_rgba(color, &buf, w, h).ok_or_else(|| broken(key, "colour"))?;
    Ok(Rgba { w, h, px })
}

fn decode_jpeg(key: &str, bytes: &[u8]) -> Result<Rgba, Vec<Message>> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default()
        .set_max_width(L::IMAGE_SIDE as usize)
        .set_max_height(L::IMAGE_SIDE as usize)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), opts);
    d.decode_headers()
        .map_err(|e| broken(key, &format!("{e:?}")))?;
    let info = d.info().ok_or_else(|| broken(key, "header"))?;
    let px = d.decode().map_err(|e| broken(key, &format!("{e:?}")))?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    let px = to_rgba(png::ColorType::Rgb, &px, w, h).ok_or_else(|| broken(key, "colour"))?;
    Ok(Rgba { w, h, px })
}

/// Writes an RGBA image as PNG (without metadata).
pub fn encode_png(img: &Rgba) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, img.w, img.h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().ok()?;
        w.write_image_data(&img.px).ok()?;
        w.finish().ok()?;
    }
    Some(out)
}

/// Highest pixel opacity (0…1).
pub fn alpha_max(img: &Rgba) -> f64 {
    f64::from(img.px.chunks_exact(4).map(|p| p[3]).max().unwrap_or(255)) / 255.0
}

/// 5th and 95th percentile of relative luminance (visible pixels).
pub fn luma_percentiles(img: &Rgba) -> Option<[f64; 2]> {
    let n = (img.w as usize) * (img.h as usize);
    let step = (n / 40_000).max(1);
    let mut v: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < n {
        if let Some(p) = img.px.get(i * 4..i * 4 + 4) {
            if p[3] >= 8 {
                let c = crate::color::Rgb(p[0], p[1], p[2]);
                v.push(c.luminance());
            }
        }
        i += step;
    }
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v.get(((v.len() - 1) as f64 * q).round() as usize).copied();
    Some([at(0.05)?, at(0.95)?])
}

/// Luminance and opacity in cells (at most 64 × 64), for parts of an
/// image (center of a nine-slice image, 2027-01-K2).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LumaGrid {
    /// Image width and height.
    pub size: [u32; 2],
    /// Edge length of a cell in px.
    pub cell: [u32; 2],
    /// Cells per row.
    pub nx: u32,
    /// Per cell: lowest and highest luminance of visible pixels (1/0 without visible ones),
    /// lowest and highest opacity.
    pub cells: Vec<[f64; 4]>,
}

impl LumaGrid {
    /// Area in the rectangle `[x0, y0, x1, y1)` (px): `(lo, hi, alpha_min, alpha_max)`.
    pub fn range(&self, r: [f64; 4]) -> Option<(f64, f64, f64, f64)> {
        let [cw, ch] = self.cell;
        if cw == 0 || ch == 0 || self.nx == 0 {
            return None;
        }
        let ny = (self.cells.len() as u32) / self.nx;
        let x0 = (r[0].max(0.0) as u32 / cw).min(self.nx.saturating_sub(1));
        let y0 = (r[1].max(0.0) as u32 / ch).min(ny.saturating_sub(1));
        let x1 = ((r[2].max(0.0) as u32).div_ceil(cw)).clamp(x0 + 1, self.nx);
        let y1 = ((r[3].max(0.0) as u32).div_ceil(ch)).clamp(y0 + 1, ny);
        let mut out: Option<(f64, f64, f64, f64)> = None;
        for y in y0..y1 {
            for x in x0..x1 {
                let Some(c) = self.cells.get((y * self.nx + x) as usize) else {
                    continue;
                };
                out = Some(match out {
                    None => (c[0], c[1], c[2], c[3]),
                    Some((lo, hi, a0, a1)) => {
                        (lo.min(c[0]), hi.max(c[1]), a0.min(c[2]), a1.max(c[3]))
                    }
                });
            }
        }
        out.filter(|o| o.0 <= o.1 || o.3 < 8.0 / 255.0)
    }
}

/// Cells for images up to 1024 px per side.
pub fn luma_grid(img: &Rgba) -> Option<LumaGrid> {
    if img.w == 0 || img.h == 0 || img.w > 1024 || img.h > 1024 {
        return None;
    }
    let cw = img.w.div_ceil(64);
    let ch = img.h.div_ceil(64);
    let nx = img.w.div_ceil(cw);
    let ny = img.h.div_ceil(ch);
    let mut cells = vec![[1.0f64, 0.0, 1.0, 0.0]; (nx * ny) as usize];
    for y in 0..img.h {
        for x in 0..img.w {
            let i = ((y * img.w + x) * 4) as usize;
            let Some(p) = img.px.get(i..i + 4) else {
                continue;
            };
            let Some(c) = cells.get_mut(((y / ch) * nx + x / cw) as usize) else {
                continue;
            };
            let a = f64::from(p[3]) / 255.0;
            c[2] = c[2].min(a);
            c[3] = c[3].max(a);
            if p[3] >= 8 {
                let l = crate::color::Rgb(p[0], p[1], p[2]).luminance();
                c[0] = c[0].min(l);
                c[1] = c[1].max(l);
            }
        }
    }
    Some(LumaGrid {
        size: [img.w, img.h],
        cell: [cw, ch],
        nx,
        cells,
    })
}

fn check_size(key: &str, decl: &AssetDecl, w: u32, h: u32) -> Result<(), Vec<Message>> {
    if decl.w != Some(w) || decl.h != Some(h) {
        return Err(mismatch(
            key,
            format!(
                "{key}: the file is {w} × {h}, the look says {} × {}.",
                decl.w.unwrap_or(0),
                decl.h.unwrap_or(0)
            ),
        ));
    }
    Ok(())
}

/// Still image (`image`, `pattern`).
pub fn still(key: &str, decl: &AssetDecl, bytes: &[u8]) -> Result<Prepared, Vec<Message>> {
    // Limits before decoding (A-22): dimensions from the headers.
    let (w, h, _) = header_size(bytes).ok_or_else(|| broken(key, "header"))?;
    check_size(key, decl, w, h)?;
    let img = match super::sniff(bytes) {
        Some("image/png") => decode_png_still(key, bytes)?,
        Some("image/webp") => decode_webp_still(key, bytes)?,
        Some("image/jpeg") if decl.kind == "image" => decode_jpeg(key, bytes)?,
        _ => {
            return Err(vec![
                Message::error(
                    "look.asset.format",
                    &path(key),
                    format!(
                        "{key}: use PNG, JPEG or WebP for images and PNG or WebP for patterns."
                    ),
                )
                .with("key", key),
            ]);
        }
    };
    check_size(key, decl, img.w, img.h)?;
    let data = encode_png(&img).ok_or_else(|| broken(key, "encode"))?;
    let mut p = Prepared::new("image/png", data);
    p.luma = luma_percentiles(&img);
    p.alpha_max = alpha_max(&img);
    p.size = Some([img.w, img.h]);
    p.grid = luma_grid(&img);
    Ok(p)
}

struct Frames {
    w: u32,
    h: u32,
    frames: Vec<(Vec<u8>, u32)>,
}

fn decode_webp_anim(key: &str, bytes: &[u8]) -> Result<Frames, Vec<Message>> {
    let mut d = image_webp::WebPDecoder::new(Cursor::new(bytes))
        .map_err(|e| broken(key, &e.to_string()))?;
    d.set_memory_limit(MEM);
    if !d.is_animated() {
        return Err(vec![
            Message::error(
                "look.asset.format",
                &path(key),
                format!("{key}: the file is not animated. Declare it with kind image."),
            )
            .with("key", key),
        ]);
    }
    let (w, h) = d.dimensions();
    let n = d.num_frames();
    if n > L::ANIM_FRAMES || w > L::ANIM_SIDE || h > L::ANIM_SIDE {
        return Err(limit(
            key,
            format!("{key}: at most {} frames of 1024 × 1024.", L::ANIM_FRAMES),
        ));
    }
    let size = d.output_buffer_size().ok_or_else(|| broken(key, "size"))?;
    let color = if d.has_alpha() {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    let mut frames = Vec::new();
    for _ in 0..n {
        let mut buf = vec![0u8; size];
        let delay = d
            .read_frame(&mut buf)
            .map_err(|e| broken(key, &e.to_string()))?;
        frames.push((
            to_rgba(color, &buf, w, h).ok_or_else(|| broken(key, "colour"))?,
            delay,
        ));
    }
    Ok(Frames { w, h, frames })
}

fn decode_apng(key: &str, bytes: &[u8]) -> Result<Frames, Vec<Message>> {
    let mut d = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MEM });
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    d.set_ignore_text_chunk(true);
    d.set_ignore_iccp_chunk(true);
    let mut r = d.read_info().map_err(|e| broken(key, &e.to_string()))?;
    let (w, h) = (r.info().width, r.info().height);
    let Some(ac) = r.info().animation_control else {
        return Err(vec![
            Message::error(
                "look.asset.format",
                &path(key),
                format!("{key}: the file is not animated. Declare it with kind image."),
            )
            .with("key", key),
        ]);
    };
    if ac.num_frames > L::ANIM_FRAMES || w > L::ANIM_SIDE || h > L::ANIM_SIDE {
        return Err(limit(
            key,
            format!("{key}: at most {} frames of 1024 × 1024.", L::ANIM_FRAMES),
        ));
    }
    let size = r.output_buffer_size().ok_or_else(|| broken(key, "size"))?;
    let mut canvas = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut frames = Vec::new();
    // The default image only counts as part of the animation with an fcTL before it.
    let mut guard = 0;
    while frames.len() < ac.num_frames as usize && guard <= ac.num_frames {
        guard += 1;
        let mut buf = vec![0u8; size];
        let out = r
            .next_frame(&mut buf)
            .map_err(|e| broken(key, &e.to_string()))?;
        let Some(fc) = r.info().frame_control else {
            continue;
        };
        let sub = to_rgba(out.color_type, &buf, out.width, out.height)
            .ok_or_else(|| broken(key, "colour"))?;
        let before = canvas.clone();
        for y in 0..fc.height {
            for x in 0..fc.width {
                let (cx, cy) = (x + fc.x_offset, y + fc.y_offset);
                if cx >= w || cy >= h {
                    return Err(broken(key, "frame outside the image"));
                }
                let si = ((y * fc.width + x) * 4) as usize;
                let ci = ((cy * w + cx) * 4) as usize;
                let (Some(s), Some(c)) = (sub.get(si..si + 4), canvas.get_mut(ci..ci + 4)) else {
                    return Err(broken(key, "frame"));
                };
                if fc.blend_op == png::BlendOp::Source || s[3] == 255 {
                    c.copy_from_slice(s);
                } else if s[3] > 0 {
                    let a = f64::from(s[3]) / 255.0;
                    let ba = f64::from(c[3]) / 255.0;
                    let oa = a + ba * (1.0 - a);
                    for k in 0..3 {
                        let v =
                            (f64::from(s[k]) * a + f64::from(c[k]) * ba * (1.0 - a)) / oa.max(1e-9);
                        c[k] = v.round().clamp(0.0, 255.0) as u8;
                    }
                    c[3] = (oa * 255.0).round() as u8;
                }
            }
        }
        let den = if fc.delay_den == 0 {
            100
        } else {
            u32::from(fc.delay_den)
        };
        let delay = u32::from(fc.delay_num) * 1000 / den;
        frames.push((canvas.clone(), delay));
        match fc.dispose_op {
            png::DisposeOp::None => {}
            png::DisposeOp::Background => {
                for y in 0..fc.height {
                    for x in 0..fc.width {
                        let ci = (((y + fc.y_offset) * w + x + fc.x_offset) * 4) as usize;
                        if let Some(c) = canvas.get_mut(ci..ci + 4) {
                            c.copy_from_slice(&[0, 0, 0, 0]);
                        }
                    }
                }
            }
            png::DisposeOp::Previous => canvas = before,
        }
    }
    if frames.len() != ac.num_frames as usize {
        return Err(broken(key, "missing frames"));
    }
    Ok(Frames { w, h, frames })
}

fn encode_apng(f: &Frames) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, f.w, f.h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_animated(u32::try_from(f.frames.len()).ok()?, 0)
            .ok()?;
        let mut w = e.write_header().ok()?;
        for (px, delay) in &f.frames {
            w.set_frame_delay(u16::try_from((*delay).min(65_535)).ok()?, 1000)
                .ok()?;
            w.write_image_data(px).ok()?;
        }
        w.finish().ok()?;
    }
    Some(out)
}

/// Animated image (`anim`): WebP or APNG.
pub fn anim(key: &str, decl: &AssetDecl, bytes: &[u8]) -> Result<Prepared, Vec<Message>> {
    let (w, h, n) = header_size(bytes).ok_or_else(|| broken(key, "header"))?;
    check_size(key, decl, w, h)?;
    if n > L::ANIM_FRAMES {
        return Err(limit(
            key,
            format!("{key}: {n} frames; the limit is {}.", L::ANIM_FRAMES),
        ));
    }
    let f = match super::sniff(bytes) {
        Some("image/webp") => decode_webp_anim(key, bytes)?,
        Some("image/png") => decode_apng(key, bytes)?,
        _ => {
            return Err(vec![
                Message::error(
                    "look.asset.format",
                    &path(key),
                    format!("{key}: animated images are WebP or APNG."),
                )
                .with("key", key),
            ]);
        }
    };
    let total: u64 = f.frames.iter().map(|(_, d)| u64::from(*d)).sum();
    if decl.frames != Some(f.frames.len() as u32) {
        return Err(mismatch(
            key,
            format!(
                "{key}: the file has {} frames, the look says {}.",
                f.frames.len(),
                decl.frames.unwrap_or(0)
            ),
        ));
    }
    if f.frames
        .iter()
        .any(|(_, d)| u64::from(*d) < L::ANIM_FRAME_MIN_MS)
    {
        return Err(limit(
            key,
            format!("{key}: each frame shows at least 40 ms."),
        ));
    }
    if total > L::ANIM_MS {
        return Err(limit(
            key,
            format!("{key}: one run lasts {total} ms; the limit is 10 000 ms."),
        ));
    }
    if decl.ms.is_some_and(|ms| ms.abs_diff(total) > 50) {
        return Err(mismatch(
            key,
            format!(
                "{key}: one run lasts {total} ms, the look says {} ms.",
                decl.ms.unwrap_or(0)
            ),
        ));
    }
    // Flash check over two loops.
    let mut samples: Vec<Sample> = Vec::new();
    let mut t = 0.0;
    for _ in 0..2 {
        for (px, d) in &f.frames {
            samples.push(flash::sample_rgba(t, f.w, f.h, px));
            t += f64::from(*d);
        }
    }
    let flashes = flash::flashes_per_second(&samples);
    let first = f
        .frames
        .first()
        .map(|(px, _)| px.clone())
        .unwrap_or_default();
    let still_img = Rgba {
        w: f.w,
        h: f.h,
        px: first,
    };
    let still = encode_png(&still_img).ok_or_else(|| broken(key, "encode"))?;
    let mut messages = Vec::new();
    let flash_blocked = flashes > L::FLASHES_PER_SECOND;
    if flash_blocked {
        messages.push(
            Message::note(
                "look.flash_blocked",
                &path(key),
                format!("{key} flashes too fast and is shown as a still image."),
            )
            .with("key", key),
        );
    }
    let data = if flash_blocked {
        Vec::new()
    } else {
        encode_apng(&f).ok_or_else(|| broken(key, "encode"))?
    };
    Ok(Prepared {
        grid: None,
        mime: "image/png".into(),
        data,
        luma: luma_percentiles(&still_img),
        alpha_max: alpha_max(&still_img),
        still: Some(still),
        flash_blocked,
        size: Some([f.w, f.h]),
        messages,
    })
}

/// Duration of one loop of an animated image in ms.
pub fn anim_duration(bytes: &[u8]) -> Option<u64> {
    let f = match super::sniff(bytes)? {
        "image/webp" => decode_webp_anim("probe", bytes).ok()?,
        "image/png" => decode_apng("probe", bytes).ok()?,
        _ => return None,
    };
    Some(f.frames.iter().map(|(_, d)| u64::from(*d)).sum())
}
