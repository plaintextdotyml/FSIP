//! Attack and rule tests for `look@1` (draft 9.6): every case is a look
//! or file that attempts harm, with the checker's expected response.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::collections::BTreeMap;

use fsip_look::color::{self, Rgb};
use fsip_look::media::{self, hash_of};
use fsip_look::{Bundle, BundleOptions, Options, check_bundle, check_document};
use serde_json::{Value, json};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Entry in `assets` from a file (as Studio creates it).
fn entry(bytes: &[u8], kind: &str) -> Value {
    let p = media::probe(bytes).unwrap();
    let mut v =
        json!({"hash": p.hash, "kind": kind, "mime": p.mime, "bytes": p.bytes, "decorative": true});
    if let (Some(w), Some(h)) = (p.w, p.h) {
        v["w"] = json!(w);
        v["h"] = json!(h);
    }
    if kind == "anim" {
        v["frames"] = json!(p.frames.unwrap());
        v["ms"] = json!(p.ms.unwrap());
        v["mime"] = json!(if p.mime == "image/png" {
            "image/apng"
        } else {
            p.mime.as_str()
        });
    }
    v
}

fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = media::image::Rgba {
        w,
        h,
        px: rgba.repeat((w * h) as usize),
    };
    media::image::encode_png(&img).unwrap()
}

fn run(doc: &Value, files: &BTreeMap<String, Vec<u8>>) -> Bundle {
    let bytes = serde_json::to_vec(doc).unwrap();
    check_bundle(
        &bytes,
        &mut |k, d, r| {
            if d.kind == "video" {
                let h = d.renditions.get(r)?.hash.clone();
                return files.values().find(|b| hash_of(b) == h).cloned();
            }
            files.get(k).cloned()
        },
        &BundleOptions {
            all_renditions: true,
            ..BundleOptions::default()
        },
    )
}

fn codes(b: &Bundle) -> Vec<String> {
    b.messages.iter().map(|m| m.code.clone()).collect()
}

fn has(b: &Bundle, code: &str) -> bool {
    b.messages.iter().any(|m| m.code == code)
}

fn minimal() -> Value {
    json!({"look": 1, "schemes": ["light", "dark"], "palette": {"accent": "#1f6f5c"}})
}

#[test]
fn smallest_look_is_valid() {
    let b = run(&minimal(), &BTreeMap::new());
    assert!(!b.rejected, "{:?}", codes(&b));
    let r = b.resolved.clone().unwrap();
    assert_eq!(
        r.light.as_ref().unwrap().colors["accent"],
        Rgb::parse("#1f6f5c").unwrap()
    );
    // A look without errors, without notices.
    assert!(b.messages.is_empty(), "{:?}", codes(&b));
}

#[test]
fn version_and_schemes() {
    let b = run(&json!({"look": 2, "schemes": ["light"]}), &BTreeMap::new());
    assert!(b.rejected && has(&b, "look.version"));
    let b = run(&json!({"look": 1, "schemes": ["sepia"]}), &BTreeMap::new());
    assert!(b.rejected);
    let b = run(&json!({"look": 1}), &BTreeMap::new());
    assert!(b.rejected);
}

/// A-10: injection via every string field.
#[test]
fn a10_injection_is_refused_or_text() {
    let evil = [
        "red;background:url(https://evil.example/x)",
        "</style><script>alert(1)</script>",
        "var(--c-bg)",
        "expression(1)",
        "\\0061",
        "url(x)",
    ];
    for e in evil {
        let docs = [
            json!({"look": 1, "schemes": ["light"], "palette": {"accent": e}}),
            json!({"look": 1, "schemes": ["light"], "surfaces": {"hero": {"radius": e}}}),
            json!({"look": 1, "schemes": ["light"], "surfaces": {"hero": {"fills": [{"color": e}]}}}),
            json!({"look": 1, "schemes": ["light"], "density": e}),
            json!({"look": 1, "schemes": ["light"], "type": {"display": {"font": e}}}),
            json!({"look": 1, "schemes": ["light"], "tiles": {"default": {"hover": e}}}),
            json!({"look": 1, "schemes": ["light"], "surfaces": {"page": {"layers": [{"kind": "fx", "fx": e}]}}}),
            json!({"look": 1, "schemes": ["light"], "surfaces": {"hero": {"fills": [{"image": e}]}}}),
            json!({"look": 1, "schemes": ["light"], "shape": {"tile_mask": e}}),
        ];
        for d in docs {
            let b = run(&d, &BTreeMap::new());
            assert!(b.rejected, "{e} in {d}");
            assert!(
                has(&b, "look.css_like") || has(&b, "look.schema") || has(&b, "look.asset.ref"),
                "{e}: {:?}",
                codes(&b)
            );
        }
        // Texts: appear literally (as text) or are rejected; never as a style value.
        let d = json!({"look": 1, "schemes": ["light"], "name": e});
        let b = run(&d, &BTreeMap::new());
        let out = serde_json::to_string(&b.resolved).unwrap();
        assert!(!out.contains(e), "{e} reached the resolved look");
    }
    // Control and bidi characters in texts.
    for t in ["a\u{202E}b", "a\u{0007}b", "a\u{2066}b"] {
        let b = run(
            &json!({"look": 1, "schemes": ["light"], "name": t}),
            &BTreeMap::new(),
        );
        assert!(has(&b, "look.schema"), "{t:?}");
    }
    // Very long values.
    let long = "a".repeat(5000);
    let b = run(
        &json!({"look": 1, "schemes": ["light"], "name": long}),
        &BTreeMap::new(),
    );
    assert!(has(&b, "look.schema"));
}

/// A-31: URL instead of key, a hash not listed in `assets`, foreign host.
#[test]
fn a31_addresses_and_foreign_hashes() {
    for r in [
        "https://evil.example/sky.png",
        "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "/assets/abc",
        "moon",
    ] {
        let d = json!({"look": 1, "schemes": ["light"], "surfaces": {"hero": {"fills": [{"image": r}]}}});
        let b = run(&d, &BTreeMap::new());
        assert!(
            b.rejected && has(&b, "look.asset.ref"),
            "{r}: {:?}",
            codes(&b)
        );
    }
    let d = json!({"look": 1, "schemes": ["light"], "assets": {"sky": {"hash": "https://evil.example/x", "kind": "image", "mime": "image/png", "bytes": 10, "w": 1, "h": 1}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
}

/// A-12: motions at and beyond all limits.
#[test]
fn a12_motion_limits() {
    let m = |kf: Value, extra: Value| {
        let mut mo = json!({"keyframes": kf});
        if let (Some(o), Some(e)) = (mo.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                o.insert(k.clone(), v.clone());
            }
        }
        json!({"look": 1, "schemes": ["light"], "motions": {"m": mo},
               "surfaces": {"page": {"layers": [{"kind": "fx", "fx": "grain", "motion": [{"on": "loop", "use": "m"}]}]}}})
    };
    // 10^9 is clamped (notice), not taken over.
    let b = run(
        &m(json!([{"at": 0, "x": 0}, {"at": 1, "x": 1e9}]), json!({})),
        &BTreeMap::new(),
    );
    assert!(!b.rejected && has(&b, "look.clamped"));
    let r = b.resolved.unwrap();
    let k = &r.motions["m"].keys;
    assert!(k.iter().all(|k| k.props.values().all(|v| v.abs() <= 400.0)));
    // Negative duration: error.
    assert!(
        run(
            &m(
                json!([{"at": 0, "x": 0}, {"at": 1, "x": 1}]),
                json!({"duration": -5})
            ),
            &BTreeMap::new()
        )
        .rejected
    );
    // 10,000 keyframes: error.
    let many: Vec<Value> = (0..10_000)
        .map(|i| json!({"at": f64::from(i) / 9999.0, "x": 1}))
        .collect();
    assert!(run(&m(json!(many), json!({})), &BTreeMap::new()).rejected);
    // Unknown property: the motion is dropped, its use fails.
    let b = run(
        &m(
            json!([{"at": 0, "x": 0}, {"at": 1, "sparkle": 1}]),
            json!({}),
        ),
        &BTreeMap::new(),
    );
    assert!(has(&b, "look.unknown"));
    // NaN/infinity do not exist in JSON: parse error.
    let b = check_document(
        br#"{"look":1,"schemes":["light"],"motions":{"m":{"keyframes":[{"at":0,"x":NaN}]}}}"#,
    );
    assert!(b.rejected());
    // Content must not move in loops.
    let d = json!({"look": 1, "schemes": ["light"], "styles": {"s": {"motion": [{"on": "loop", "use": "float"}]}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
    // Custom name of a predefined motion.
    let d = json!({"look": 1, "schemes": ["light"], "motions": {"rise": {"keyframes": [{"at": 0, "y": 1}, {"at": 1, "y": 0}]}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
}

/// A-07 (keyframes): 2/s, 3/s ok; 4/s error; loops under 1 s; red flash.
#[test]
fn a07_keyframe_flashes() {
    let blink = |ms: u32| {
        json!({"look": 1, "schemes": ["dark"],
               "motions": {"blink": {"keyframes": [{"at": 0, "opacity": 1}, {"at": 0.5, "opacity": 0}, {"at": 1, "opacity": 1}],
                                     "duration": ms, "iterations": 10, "easing": "linear"}},
               "surfaces": {"page": {"layers": [{"kind": "fx", "fx": "grain", "motion": [{"on": "enter", "use": "blink"}]}]}}})
    };
    assert!(!has(&run(&blink(1000), &BTreeMap::new()), "look.flash"));
    assert!(!has(&run(&blink(500), &BTreeMap::new()), "look.flash"));
    let b = run(&blink(250), &BTreeMap::new());
    assert!(has(&b, "look.flash"));
    // The client drops only the motion (the rest stays).
    assert!(!b.rejected);
    let r = b.resolved.unwrap();
    assert!(!r.motions.contains_key("blink"));
    let page = &r.dark.unwrap().surfaces["page"];
    assert!(page.layers[0].motion.is_empty());
    // Loop with luminance under 1 s.
    let d = json!({"look": 1, "schemes": ["dark"],
                   "motions": {"p": {"keyframes": [{"at": 0, "opacity": 0.95}, {"at": 1, "opacity": 1}], "duration": 600, "iterations": "loop"}}});
    assert!(has(&run(&d, &BTreeMap::new()), "look.flash"));
    // Saturated red pulses.
    let d = json!({"look": 1, "schemes": ["dark"],
                   "motions": {"r": {"keyframes": [{"at": 0, "tint": "#ff0000", "tint_alpha": 0}, {"at": 0.5, "tint": "#ff0000", "tint_alpha": 0.6}, {"at": 1, "tint": "#ff0000", "tint_alpha": 0}],
                                     "duration": 3000, "iterations": "loop"}}});
    assert!(has(&run(&d, &BTreeMap::new()), "look.flash"));
}

/// A-07 (files): animated images with flashes appear only as a still image.
#[test]
fn a07_flashing_files_are_still_only() {
    for (name, kind) in [("flash.webp", "anim"), ("redflash.png", "anim")] {
        let b = data(name);
        let doc = json!({"look": 1, "schemes": ["dark"], "assets": {"fx": entry(&b, kind)},
                         "surfaces": {"hero": {"layers": [{"kind": "anim", "asset": "fx"}]}}});
        let files = BTreeMap::from([("fx".to_owned(), b)]);
        let out = run(&doc, &files);
        assert!(!out.rejected, "{name}: {:?}", out.messages);
        assert!(has(&out, "look.flash_blocked"), "{name}");
        let p = &out.prepared["fx"];
        assert!(
            p.flash_blocked && p.data.is_empty() && p.still.is_some(),
            "{name}: no flashing frame reaches the UI"
        );
        assert!(out.resolved.unwrap().assets["fx"].still_only);
    }
    // Calm animations play, rebuilt as APNG.
    for name in ["calm.webp", "calm.png"] {
        let b = data(name);
        let doc = json!({"look": 1, "schemes": ["dark"], "assets": {"a": entry(&b, "anim")}});
        let out = run(&doc, &BTreeMap::from([("a".to_owned(), b)]));
        assert!(
            !has(&out, "look.flash_blocked"),
            "{name}: {:?}",
            out.messages
        );
        let p = &out.prepared["a"];
        assert!(!p.data.is_empty() && media::sniff(&p.data) == Some("image/png"));
    }
}

/// A-22: bombs are rejected before decoding.
#[test]
fn a22_bombs() {
    // PNG header with 30,000 × 30,000 (tiny file), declared as 100 × 100.
    let mut bomb = png(1, 1, [0, 0, 0, 255]);
    // IHDR starts at byte 16: width, height.
    bomb[16..20].copy_from_slice(&30_000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&30_000u32.to_be_bytes());
    let doc = json!({"look": 1, "schemes": ["light"], "assets": {"b": {"hash": hash_of(&bomb), "kind": "image", "mime": "image/png", "bytes": bomb.len(), "w": 100, "h": 100, "decorative": true}}});
    let out = run(&doc, &BTreeMap::from([("b".to_owned(), bomb.clone())]));
    assert!(
        has(&out, "look.asset.mismatch") || has(&out, "look.asset.broken"),
        "{:?}",
        codes(&out)
    );
    // Declared as 30,000: the document itself is already invalid.
    let doc = json!({"look": 1, "schemes": ["light"], "assets": {"b": {"hash": hash_of(&bomb), "kind": "image", "mime": "image/png", "bytes": bomb.len(), "w": 30000, "h": 30000}}});
    assert!(run(&doc, &BTreeMap::new()).rejected);
    // Animation with 10,000 frames according to the document.
    let doc = json!({"look": 1, "schemes": ["light"], "assets": {"a": {"hash": hash_of(b"x"), "kind": "anim", "mime": "image/webp", "bytes": 10, "w": 32, "h": 32, "frames": 10000, "ms": 9000}}});
    assert!(run(&doc, &BTreeMap::new()).rejected);
    // WOFF2 that unpacks to 1 GiB.
    let mut w = Vec::new();
    w.extend_from_slice(b"wOF2");
    w.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    w.extend_from_slice(&60u32.to_be_bytes());
    w.extend_from_slice(&1u16.to_be_bytes());
    w.extend_from_slice(&0u16.to_be_bytes());
    w.extend_from_slice(&(1u32 << 30).to_be_bytes());
    w.resize(60, 0);
    let err = media::font::read_woff2(&w).unwrap_err();
    assert!(err.contains("3 MB"), "{err}");
    // 5,000 layers.
    let layers: Vec<Value> = (0..5000)
        .map(|_| json!({"kind": "fx", "fx": "grain"}))
        .collect();
    let b = run(
        &json!({"look": 1, "schemes": ["light"], "surfaces": {"hero": {"layers": layers}}}),
        &BTreeMap::new(),
    );
    assert!(b.rejected && has(&b, "look.budget.layers"));
    // Budget Bytes.
    let mut assets = serde_json::Map::new();
    for i in 0..12 {
        assets.insert(format!("i{i}"), json!({"hash": hash_of(&[i]), "kind": "image", "mime": "image/png", "bytes": 1_500_000, "w": 100, "h": 100, "decorative": true}));
    }
    let b = run(
        &json!({"look": 1, "schemes": ["light"], "assets": assets}),
        &BTreeMap::new(),
    );
    assert!(b.rejected && has(&b, "look.budget.bytes"));
}

/// A-23: details do not match the file.
#[test]
fn a23_mismatches() {
    let good = png(20, 10, [10, 20, 30, 255]);
    let decl = |b: &[u8], mime: &str, w: u32, h: u32, bytes: usize| {
        json!({"look": 1, "schemes": ["light"], "assets": {"p": {"hash": hash_of(b), "kind": "image", "mime": mime, "bytes": bytes, "w": w, "h": h, "decorative": true}},
               "surfaces": {"hero": {"fills": [{"image": "p"}]}}})
    };
    let files = |b: &[u8]| BTreeMap::from([("p".to_owned(), b.to_vec())]);
    let ok = run(&decl(&good, "image/png", 20, 10, good.len()), &files(&good));
    assert!(
        ok.messages.iter().all(|m| m.code == "look.contrast_fixed"),
        "{:?}",
        ok.messages
    );
    // Dark image: text becomes light (not gray).
    let hero = &ok
        .resolved
        .as_ref()
        .unwrap()
        .light
        .as_ref()
        .unwrap()
        .surfaces["hero"];
    assert!(
        hero.text.color.luminance() > 0.3,
        "{}",
        hero.text.color.hex()
    );
    assert!(has(
        &run(&decl(&good, "image/png", 21, 10, good.len()), &files(&good)),
        "look.asset.mismatch"
    ));
    assert!(has(
        &run(
            &decl(&good, "image/png", 20, 10, good.len() + 1),
            &files(&good)
        ),
        "look.asset.mismatch"
    ));
    // PNG with JPEG content.
    let jpg = data("still.jpg");
    assert!(has(
        &run(&decl(&jpg, "image/png", 48, 32, jpg.len()), &files(&jpg)),
        "look.asset.mismatch"
    ));
    // SVG as image/png.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    let out = run(&decl(svg, "image/png", 1, 1, svg.len()), &files(svg));
    assert!(has(&out, "look.asset.format"), "{:?}", codes(&out));
    // Wrong hash.
    let mut other = good.clone();
    other.push(0);
    let out = run(
        &decl(&good, "image/png", 20, 10, other.len()),
        &files(&other),
    );
    assert!(has(&out, "look.asset.mismatch"));
    // Broken file: truncated.
    let cut = good[..good.len() - 12].to_vec();
    let out = run(&decl(&cut, "image/png", 20, 10, cut.len()), &files(&cut));
    assert!(has(&out, "look.asset.broken"), "{:?}", codes(&out));
    // A single broken file: only its use is dropped.
    let r = out.resolved.unwrap();
    assert!(r.light.unwrap().surfaces["hero"].fills.is_empty());
    // JPEG and WebP are rebuilt as PNG.
    for (name, mime) in [("still.jpg", "image/jpeg"), ("still.webp", "image/webp")] {
        let b = data(name);
        let out = run(&decl(&b, mime, 48, 32, b.len()), &files(&b));
        assert!(
            out.messages.iter().all(|m| m.code == "look.contrast_fixed"),
            "{name}: {:?}",
            out.messages
        );
        assert_eq!(media::sniff(&out.prepared["p"].data), Some("image/png"));
    }
}

/// Video: container, audio track, dimensions.
#[test]
fn video_containers() {
    let webm = data("ok.webm");
    let mp4 = data("ok.mp4");
    let poster = png(64, 36, [20, 20, 20, 255]);
    let info = media::video::read_webm(&webm).unwrap();
    assert_eq!((info.codec.as_str(), info.w, info.h), ("vp9", 64, 36));
    let info4 = media::video::read_mp4(&mp4).unwrap();
    assert_eq!((info4.codec.as_str(), info4.w, info4.h), ("h264", 64, 36));
    let doc = |w: u32| {
        json!({"look": 1, "schemes": ["dark"], "assets": {
            "poster": {"hash": hash_of(&poster), "kind": "image", "mime": "image/png", "bytes": poster.len(), "w": 64, "h": 36, "decorative": true},
            "loop": {"kind": "video", "w": w, "h": 36, "ms": info.ms, "fps": 10, "poster": "poster", "renditions": [
                {"hash": hash_of(&webm), "mime": "video/webm", "codec": "vp9", "bytes": webm.len()},
                {"hash": hash_of(&mp4), "mime": "video/mp4", "codec": "h264", "bytes": mp4.len()}]}},
            "surfaces": {"masthead": {"layers": [{"kind": "video", "asset": "loop"}]}}})
    };
    let files = BTreeMap::from([
        ("poster".to_owned(), poster.clone()),
        ("v1".into(), webm.clone()),
        ("v2".into(), mp4.clone()),
    ]);
    let out = run(&doc(64), &files);
    assert!(
        out.messages.iter().all(|m| m.code == "look.contrast_fixed"),
        "{:?}",
        out.messages
    );
    let r = out.resolved.unwrap();
    let mast = &r.dark.unwrap().surfaces["masthead"];
    assert_eq!(mast.layers[0].kind, "video");
    // Video: text above it gets a scrim, scrim plates are visible.
    assert!(mast.text.veil.is_some() && mast.guard.alpha >= 0.85);
    assert!(has(&run(&doc(65), &files), "look.asset.mismatch"));
    // Audio track.
    assert!(matches!(
        media::video::read_webm(&data("audio.webm")),
        Err(media::video::Refusal::Audio)
    ));
    assert!(matches!(
        media::video::read_mp4(&data("audio.mp4")),
        Err(media::video::Refusal::Audio)
    ));
    // Truncated, garbage data.
    assert!(media::video::read_webm(&webm[..webm.len() / 2]).is_err());
    assert!(media::video::read_mp4(&mp4[..40]).is_err());
    assert!(media::video::read_webm(&[0x1A, 0x45, 0xDF, 0xA3, 0xFF]).is_err());
    // Video only as the bottom layer and only in masthead/hero/product_header.
    let d = json!({"look": 1, "schemes": ["dark"], "assets": doc(64)["assets"].clone(),
                   "surfaces": {"page": {"layers": [{"kind": "video", "asset": "loop"}]}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
    // No video without a poster.
    let mut d = doc(64);
    d["assets"]["loop"]
        .as_object_mut()
        .unwrap()
        .remove("poster");
    assert!(run(&d, &BTreeMap::new()).rejected);
}

/// A-43: forward compatibility per table 8.2.
#[test]
fn a43_forward_compatibility() {
    let d = json!({"look": 1, "schemes": ["light"], "sparkle": true, "x-test": 1,
                   "shape": {"tile_mask": "lozenge"},
                   "tiles": {"default": {"variant": "hologram"}},
                   "surfaces": {"hero": {"edge_bottom": "lightning", "fills": [{"pattern": "p", "blend": "dodge"}]},
                                "page": {"layers": [{"kind": "particles3d"}, {"kind": "fx", "fx": "lava", "fallback": "embers"}]}},
                   "product": {"header": {"arrange": "diagonal"}},
                   "assets": {"p": {"hash": hash_of(b"p"), "kind": "pattern", "mime": "image/png", "bytes": 1, "w": 16, "h": 16},
                              "h": {"hash": hash_of(b"h"), "kind": "hologram"}}});
    let b = check_document(&serde_json::to_vec(&d).unwrap());
    assert!(!b.rejected(), "{:?}", b.messages);
    let l = b.base.unwrap();
    assert_eq!(l.tiles["default"].variant, "card");
    assert_eq!(l.product.arrange, "plain");
    assert!(matches!(&l.shape.tile_mask, Some(fsip_look::model::Mask::Named(n)) if n == "round"));
    assert!(l.surfaces["hero"].edge_bottom.is_none());
    assert!(!l.assets.contains_key("h"));
    let page = &l.surfaces["page"];
    assert_eq!(page.layers.len(), 1);
    assert_eq!(page.layers[0].fx.as_ref().unwrap().name, "embers");
    assert!(b.messages.iter().any(|m| m.code == "look.fx.unknown"));
    assert!(b.messages.iter().all(|m| !m.path.contains("x-test")));
}

/// Contrast (P-6): for random palettes every text meets the target; scrim plates
/// keep 4.5:1, the primary button 3:1 against the plate (A-03).
#[test]
fn contrast_property_and_a03_guards() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut hex = || format!("#{:06x}", rnd() & 0xFF_FFFF);
    for i in 0..150 {
        let bg = hex();
        let accent = if i % 5 == 0 { bg.clone() } else { hex() };
        let d = json!({"look": 1, "schemes": ["light", "dark"],
            "palette": {"bg": bg, "surface": hex(), "text": hex(), "text_muted": hex(), "accent": accent, "c1": hex(), "c2": hex()},
            "surfaces": {
                "hero": {"fills": [{"gradient": "linear", "angle": 30, "stops": [{"at": 0, "color": "c1"}, {"at": 1, "color": "c2", "alpha": 0.7}]}]},
                "masthead": {"fills": [{"color": "accent"}], "layers": [{"kind": "fx", "fx": "snow", "z": "front", "params": {"density": 1, "alpha": 1}}]},
                "tile": {"fills": [{"color": "c1", "alpha": 0.4}]}}});
        let b = run(&d, &BTreeMap::new());
        assert!(!b.rejected, "{:?}", b.messages);
        let r = b.resolved.unwrap();
        for s in [r.light.as_ref().unwrap(), r.dark.as_ref().unwrap()] {
            for (name, sv) in &s.surfaces {
                let g = &sv.guard;
                let plate = g.plate;
                assert!(
                    color::ratio(g.text, plate) >= 4.5,
                    "{name}: guard text {} on {}",
                    g.text.hex(),
                    plate.hex()
                );
                assert!(
                    color::ratio(g.on_accent, g.accent) >= 4.5,
                    "{name}: button label"
                );
                assert!(
                    color::ratio(g.accent, plate) >= 3.0,
                    "{name}: button {} vs plate {}",
                    g.accent.hex(),
                    plate.hex()
                );
                if g.alpha > 0.0 {
                    assert!(g.alpha >= 0.85);
                }
                // Text without a scrim against solid surfaces: 4.5:1.
                if sv.fills.len() == 1 {
                    if let fsip_look::resolve::FillView::Color { color: c, alpha } = &sv.fills[0] {
                        if *alpha == 1.0 && sv.layers.is_empty() && sv.text.veil.is_none() {
                            assert!(color::ratio(sv.text.color, *c) >= 4.5, "{name}");
                        }
                    }
                }
            }
        }
    }
}

/// Variants: time windows, each variant valid on its own (T14), expired notices.
#[test]
fn variants_and_time() {
    let base = json!({"look": 1, "schemes": ["dark"], "palette": {"accent": "#7c5cff"},
        "variants": [
            {"id": "winter", "from": "2026-12-01T00:00:00Z", "until": "2027-01-07T00:00:00Z", "patch": {"palette": {"accent": "#9ad1ff"}}},
            {"id": "eve", "from": "2026-12-31T18:00:00", "until": "2027-01-01T06:00:00", "clock": "local", "patch": {"density": "airy"}}]});
    let bytes = serde_json::to_vec(&base).unwrap();
    let at = |t: &str, off: i64| {
        let now = fsip_look::check::parse_utc(t).unwrap();
        check_bundle(
            &bytes,
            &mut |_, _, _| None,
            &BundleOptions {
                resolve: Options {
                    now: Some(now),
                    local_offset: off,
                },
                ..BundleOptions::default()
            },
        )
    };
    let r = at("2026-11-30T00:00:00Z", 0).resolved.unwrap();
    assert_eq!(r.variant, None);
    let r = at("2026-12-14T00:00:00Z", 0).resolved.unwrap();
    assert_eq!(r.variant.as_deref(), Some("winter"));
    assert_eq!(r.dark.unwrap().colors["accent"].hex(), "#9ad1ff");
    // Wall clock: 17:30 UTC is already 18:30 in UTC+1.
    let r = at("2026-12-31T17:30:00Z", 3600).resolved.unwrap();
    assert_eq!(r.variant.as_deref(), Some("eve"));
    let b = at("2027-02-01T00:00:00Z", 0);
    assert!(has(&b, "look.variant.expired"));
    // Time bomb: an invalid variant makes the whole look invalid.
    let bomb = json!({"look": 1, "schemes": ["dark"],
        "variants": [{"id": "later", "from": "2027-06-01T00:00:00Z", "until": "2027-06-02T00:00:00Z",
                      "patch": {"palette": {"accent": "red;background:url(x)"}}}]});
    assert!(run(&bomb, &BTreeMap::new()).rejected);
    // Zu lang.
    let long = json!({"look": 1, "schemes": ["dark"],
        "variants": [{"id": "v", "from": "2026-01-01T00:00:00Z", "until": "2027-06-01T00:00:00Z", "patch": {}}]});
    assert!(run(&long, &BTreeMap::new()).rejected);
}

/// Masks as paths: limits.
#[test]
fn mask_paths() {
    let d = |path: Value| json!({"look": 1, "schemes": ["light"], "shape": {"image_mask": {"path": path}}});
    let ok = json!([
        ["M", 0, 0.1],
        ["Q", 0.5, -0.05, 1, 0.1],
        ["L", 1, 1],
        ["L", 0, 1],
        ["Z"]
    ]);
    assert!(!run(&d(ok), &BTreeMap::new()).rejected);
    assert!(run(&d(json!([["M", 0, 0], ["L", 5, 5]])), &BTreeMap::new()).rejected);
    assert!(run(&d(json!([["A", 0, 0, 1, 1, 0, 0, 0]])), &BTreeMap::new()).rejected);
    let many: Vec<Value> = (0..100).map(|_| json!(["L", 0.5, 0.5])).collect();
    assert!(run(&d(json!(many)), &BTreeMap::new()).rejected);
}

/// Vector asset: paths only.
#[test]
fn vectors() {
    let v = br##"{"vector":1,"view":[240,80],"paths":[{"id":"w","d":[["M",12,60],["C",20,10,60,10,70,60],["Z"]],"fill":"accent"},{"d":[["M",0,72],["L",240,72]],"stroke":{"color":"c2","width":2,"cap":"round"}}]}"##;
    assert!(media::vector::parse(v).is_ok());
    for bad in [
        br##"{"vector":1,"view":[10,10],"paths":[{"d":[["M",0,0]],"fill":"url(#x)"}]}"##.as_slice(),
        br##"{"vector":1,"view":[10,10],"paths":[{"d":[["M",0,0]]}],"script":"x"}"##.as_slice(),
        br##"{"vector":1,"view":[10,10],"paths":[{"d":[["M",0,0],["L",1000,0]]}]}"##.as_slice(),
        br##"{"vector":2,"view":[10,10],"paths":[]}"##.as_slice(),
    ] {
        assert!(media::vector::parse(bad).is_err());
    }
}

/// Fonts: header and tables; custom fonts never reach the UI.
#[test]
fn a21_fonts() {
    let inter = std::fs::read(format!(
        "{}/../../apps/shared-ui/shared/fonts/AtkinsonHyperlegibleMono-Variable.woff2",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let info = media::font::read_woff2(&inter).unwrap();
    assert!(info.tables.iter().any(|t| t == "glyf" || t == "CFF "));
    let doc = json!({"look": 1, "schemes": ["light"], "assets": {"brand": {"hash": hash_of(&inter), "kind": "font", "mime": "font/woff2", "bytes": inter.len(), "license": "OFL-1.1"}},
                     "type": {"display": {"font": "asset:brand", "fallback": "fraunces"}}});
    let out = run(&doc, &BTreeMap::from([("brand".to_owned(), inter)]));
    assert!(!out.rejected);
    assert!(has(&out, "look.font.disabled"));
    let r = out.resolved.unwrap();
    // Fallback font from the library, not an asset.
    assert_eq!(r.type_.display.font, "fraunces");
    assert!(!r.assets.contains_key("brand"));
    assert!(out.prepared["brand"].data.is_empty());
    // Collection, wrong length.
    let mut ttc = b"wOF2ttcf".to_vec();
    ttc.resize(60, 0);
    assert!(media::font::read_woff2(&ttc).is_err());
}

/// Effects: in front only precipitation/material, opacity limited, one per surface.
#[test]
fn effects() {
    let d = json!({"look": 1, "schemes": ["dark"], "surfaces": {"page": {"layers": [{"kind": "fx", "fx": "light_rays", "z": "front"}]}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
    let d = json!({"look": 1, "schemes": ["dark"], "surfaces": {"page": {"layers": [{"kind": "fx", "fx": "snow", "z": "front", "params": {"alpha": 1}}]}}});
    let b = run(&d, &BTreeMap::new());
    assert!(!b.rejected);
    let r = b.resolved.unwrap();
    assert!(r.dark.unwrap().surfaces["page"].layers[0].params["alpha"] <= 0.4);
    // Images must not go in front of the content.
    let d = json!({"look": 1, "schemes": ["dark"], "surfaces": {"page": {"layers": [{"kind": "text_deco", "text": "SALE", "z": "front"}]}}});
    assert!(run(&d, &BTreeMap::new()).rejected);
    // The client's effect library: all required effects are known.
    for n in [
        "snow",
        "stars",
        "grain",
        "waves",
        "light_rays",
        "particles_soft",
    ] {
        assert!(fsip_look::fx::rendered(n), "{n}");
    }
}

// ---------------------------------------------------------------- 2027-01-K2

/// Frame for nine-slice images: 24 × 24, 8 px inset, light center.
fn frame_png() -> Vec<u8> {
    let (w, h) = (24u32, 24u32);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let edge = !(8..16).contains(&x) || !(8..16).contains(&y);
            px.extend_from_slice(if edge {
                &[40, 30, 20, 255]
            } else {
                &[240, 232, 210, 255]
            });
        }
    }
    media::image::encode_png(&media::image::Rgba { w, h, px }).unwrap()
}

fn slice_look(fill: Value) -> (Value, BTreeMap<String, Vec<u8>>) {
    let f = frame_png();
    let v = br##"{"vector":1,"view":[10,10],"paths":[{"d":[["M",0,0],["L",10,10]],"stroke":{"color":"accent","width":1}}]}"##;
    let d = json!({"look": 1, "schemes": ["light"], "palette": {"accent": "#1f6f5c"},
        "assets": {"frame": entry(&f, "image"),
                   "art": {"hash": hash_of(v), "kind": "vector", "mime": "application/vnd.fsip.vector+json", "bytes": v.len()}},
        "surfaces": {"hero": {"fills": [fill]}}});
    let files = BTreeMap::from([("frame".to_owned(), f), ("art".to_owned(), v.to_vec())]);
    (d, files)
}

#[test]
fn k2_slice_fill_is_resolved() {
    let (d, files) = slice_look(
        json!({"slice": "frame", "insets": [8, 8, 8, 8], "repeat": "round", "scale": 2, "pixelated": true}),
    );
    let b = run(&d, &files);
    assert!(!b.rejected, "{:?}", codes(&b));
    let r = b.resolved.unwrap();
    let hero = &r.light.as_ref().unwrap().surfaces["hero"];
    match &hero.fills[0] {
        fsip_look::resolve::FillView::Slice {
            slice,
            width,
            fill,
            repeat,
            pixelated,
            ..
        } => {
            assert_eq!(*slice, [8.0; 4]);
            assert_eq!(*width, [16.0; 4]);
            assert!(*fill && *pixelated);
            assert_eq!(repeat, "round");
        }
        f => panic!("{f:?}"),
    }
    assert!(!hero.busy, "a frame with a calm middle is no busy ground");
    assert_eq!(b.budgets.slices, 1);
}

#[test]
fn k2_slice_attacks() {
    // Insets that leave no center, negative or fractional insets, all 0.
    for insets in [
        json!([12, 8, 12, 8]),
        json!([8, 20, 8, 4]),
        json!([-1, 8, 8, 8]),
        json!([8.5, 8, 8, 8]),
        json!([0, 0, 0, 0]),
        json!([9999, 1, 1, 1]),
        json!([8, 8, 8]),
        json!("8 8 8 8"),
    ] {
        let (d, files) = slice_look(json!({"slice": "frame", "insets": insets}));
        let b = run(&d, &files);
        assert!(b.rejected, "{insets}: {:?}", codes(&b));
        assert!(has(&b, "look.slice") || has(&b, "look.schema"), "{insets}");
    }
    // Huge factor: clamped, drawn borders at most 96 px.
    let (d, files) = slice_look(json!({"slice": "frame", "insets": [8, 8, 8, 8], "scale": 1000}));
    let b = run(&d, &files);
    assert!(!b.rejected && has(&b, "look.clamped"), "{:?}", codes(&b));
    let r = b.resolved.unwrap();
    if let fsip_look::resolve::FillView::Slice { width, .. } =
        &r.light.as_ref().unwrap().surfaces["hero"].fills[0]
    {
        assert!(width.iter().all(|w| *w <= 96.0), "{width:?}");
    }
    let (d, files) = slice_look(
        json!({"slice": "frame", "insets": [8, 8, 8, 8], "width": [500, 64, 64, 64], "scale": 4}),
    );
    let b = run(&d, &files);
    assert!(!b.rejected, "{:?}", codes(&b));
    // Wrong kind: vector, unknown key, URL instead of key, CSS in repeat mode.
    let (d, files) = slice_look(json!({"slice": "art", "insets": [1, 1, 1, 1]}));
    let b = run(&d, &files);
    assert!(b.rejected && has(&b, "look.schema"), "{:?}", codes(&b));
    let (d, files) = slice_look(json!({"slice": "nope", "insets": [1, 1, 1, 1]}));
    assert!(has(&run(&d, &files), "look.asset.ref"));
    let (d, files) =
        slice_look(json!({"slice": "https://evil.example/x.png", "insets": [1, 1, 1, 1]}));
    assert!(has(&run(&d, &files), "look.asset.ref"));
    let (d, files) =
        slice_look(json!({"slice": "frame", "insets": [8, 8, 8, 8], "repeat": "url(x)"}));
    assert!(has(&run(&d, &files), "look.css_like"));
    // Two nine-slice images in one surface.
    let (mut d, files) = slice_look(json!({"slice": "frame", "insets": [8, 8, 8, 8]}));
    d["surfaces"]["hero"]["fills"] = json!([
        {"slice": "frame", "insets": [8, 8, 8, 8]},
        {"slice": "frame", "insets": [4, 4, 4, 4]}
    ]);
    let b = run(&d, &files);
    assert!(b.rejected && has(&b, "look.slice"));
    // Image too large for a nine-slice image.
    let big = png(1100, 20, [0, 0, 0, 255]);
    let d = json!({"look": 1, "schemes": ["light"], "assets": {"big": entry(&big, "image")},
        "surfaces": {"hero": {"fills": [{"slice": "big", "insets": [4, 4, 4, 4]}]}}});
    let b = run(&d, &BTreeMap::from([("big".to_owned(), big)]));
    assert!(b.rejected && has(&b, "look.slice"));
}

#[test]
fn k2_buttons_resolve_with_safety() {
    let f = frame_png();
    let d = json!({"look": 1, "schemes": ["light", "dark"], "palette": {"accent": "#1f6f5c"},
    "assets": {"frame": entry(&f, "image")},
    "shape": {"shadows": {"lift": [{"y": 4, "blur": 12, "color": "#000000", "alpha": 0.3}]}},
    "buttons": {
        "primary": {"fills": [{"gradient": "linear", "angle": 180, "stops": [{"at": 0, "color": "#ffd166"}, {"at": 1, "color": "#f4a020"}]}],
                    "radius": "s", "shadow": "lift", "glow": {"color": "accent", "size": 10, "alpha": 0.4},
                    "case": "upper", "tracking": 0.08, "min_height": 44, "motion": "sink",
                    "hover": {"glow": {"color": "accent", "size": 16, "alpha": 0.6}},
                    "busy": {"fills": [{"color": "#333333"}]}},
        "secondary": {"fills": [{"slice": "frame", "insets": [8, 8, 8, 8], "scale": 2, "pixelated": true}], "mask": "notch"},
        "link": {"fills": [{"color": "accent", "alpha": 0.12}], "radius": "pill"}
    }});
    let b = run(&d, &BTreeMap::from([("frame".to_owned(), f)]));
    assert!(!b.rejected, "{:?}", b.messages);
    assert_eq!(b.budgets.buttons, 3);
    let r = b.resolved.unwrap();
    for s in [r.light.as_ref().unwrap(), r.dark.as_ref().unwrap()] {
        let p = &s.buttons["primary"];
        assert_eq!(p.min_height, 44.0);
        assert_eq!(p.case, "upper");
        assert_eq!(p.motion, "sink");
        assert_eq!(p.states, vec!["busy".to_owned(), "hover".to_owned()]);
        assert!(p.hover.glow.as_ref().unwrap().blur == 16.0);
        // Label readable on the light gradient.
        assert!(color::ratio(p.idle.text, Rgb(0xf4, 0xa0, 0x20)) >= 4.5);
        assert!(color::ratio(p.idle.text, Rgb(0xff, 0xd1, 0x66)) >= 4.5);
        // Progress stands out from the busy button.
        assert!(color::ratio(p.progress, Rgb(0x33, 0x33, 0x33)) >= 3.0);
        assert!(color::ratio(p.on_progress, p.progress) >= 4.5);
        // Nine-slice image in the button: at most 24 px drawn.
        let sec = &s.buttons["secondary"];
        assert_eq!(sec.mask, "notch");
        match &sec.idle.fills[0] {
            fsip_look::resolve::FillView::Slice { width, .. } => {
                assert!(width.iter().all(|w| *w <= 24.0))
            }
            f => panic!("{f:?}"),
        }
    }
}

#[test]
fn k2_button_attacks() {
    let base = |b: Value| json!({"look": 1, "schemes": ["light"], "palette": {"accent": "#1f6f5c", "bg": "#ffffff"}, "buttons": b});
    // Hit area too small: clamped to 32 px.
    let b = run(
        &base(json!({"primary": {"min_height": 10}})),
        &BTreeMap::new(),
    );
    assert!(!b.rejected && has(&b, "look.clamped"));
    assert_eq!(
        b.resolved.unwrap().light.unwrap().buttons["primary"].min_height,
        32.0
    );
    // CSS, free text and foreign fields never become style.
    for bad in [
        json!({"primary": {"mask": "polygon(0 0)"}}),
        json!({"primary": {"case": "uppercase; color: red"}}),
        json!({"primary": {"text": "red"}}),
        json!({"primary": {"fills": [{"color": "var(--x)"}]}}),
        json!({"primary": {"shadow": "0 0 4px red"}}),
        json!({"primary": {"hover": {"fills": [{"image": "https://x"}]}}}),
    ] {
        let b = run(&base(bad.clone()), &BTreeMap::new());
        assert!(b.rejected, "{bad}: {:?}", codes(&b));
    }
    // The label cannot be replaced: text, image or decorative text in the button
    // are not fields of the format.
    let b = run(
        &base(json!({"primary": {"label": "FREE!!", "image": "x", "text_deco": "BUY"}})),
        &BTreeMap::new(),
    );
    assert!(!b.rejected && has(&b, "look.unknown"));
    // Unknown button kind: ignored.
    let b = run(&base(json!({"buy_now": {"radius": "s"}})), &BTreeMap::new());
    assert!(!b.rejected && has(&b, "look.unknown"));
    assert!(b.resolved.unwrap().light.unwrap().buttons.is_empty());
}

#[test]
fn k2_button_contrast_is_corrected() {
    // Primary button in the plate color, text in the same color: ring and new text color.
    let d = json!({"look": 1, "schemes": ["light"], "palette": {"bg": "#ffffff", "surface": "#ffffff", "accent": "#1f6f5c"},
        "buttons": {"primary": {"fills": [{"color": "#ffffff"}], "text": "#fefefe"},
                    "secondary": {"fills": [{"color": "#f4f4f4"}], "border": {"color": "#222222", "width": 1}}}});
    let b = run(&d, &BTreeMap::new());
    assert!(!b.rejected, "{:?}", b.messages);
    assert!(has(&b, "look.contrast_fixed"));
    let fixed = b
        .messages
        .iter()
        .find(|m| m.code == "look.contrast_fixed")
        .unwrap();
    assert!(fixed.path.starts_with("/buttons/primary"), "{}", fixed.path);
    let r = b.resolved.unwrap();
    let s = r.light.unwrap();
    let p = &s.buttons["primary"];
    assert!(p.idle.ring, "a white button on a white plate needs a ring");
    assert!(color::ratio(p.idle.text, Rgb::WHITE) >= 4.5);
    // A clear border is enough: no ring.
    assert!(!s.buttons["secondary"].idle.ring);
    // Gradient from black to white: color alone is not enough, plate behind the text.
    let d = json!({"look": 1, "schemes": ["dark"],
        "buttons": {"primary": {"fills": [{"gradient": "linear", "angle": 90, "stops": [{"at": 0, "color": "#000000"}, {"at": 1, "color": "#ffffff"}]}]}}});
    let b = run(&d, &BTreeMap::new());
    let r = b.resolved.unwrap();
    let p = &r.dark.unwrap().buttons["primary"];
    let v = p.idle.plate.as_ref().expect("label plate");
    assert!(v.alpha >= 0.05 && v.alpha <= 0.55);
}

#[test]
fn k2_buttons_in_variants() {
    let d = json!({"look": 1, "schemes": ["dark"], "palette": {"accent": "#7c5cff"},
        "buttons": {"primary": {"radius": "s"}},
        "variants": [{"id": "x", "from": "2026-12-01T00:00:00Z", "until": "2027-01-01T00:00:00Z",
                      "patch": {"buttons": {"primary": {"mask": "javascript:alert(1)"}}}}]});
    let b = run(&d, &BTreeMap::new());
    assert!(b.rejected, "an invalid variant rejects the whole look");
}
