//! Platform matrix of a release: drop three builds at once (zip for Windows,
//! `.app` for macOS, `.tar.gz` for Linux) → detection per build → pack together →
//! shared chunks per platform. Then "Add platform later": publish a version for
//! macOS only first, add Windows later (same `seq`); older versions
//! cannot be extended.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use std::io::Write;
use std::path::Path;

use common::*;
use fsip_studio_core::Studio;
use fsip_studio_core::items::ItemForm;
use fsip_studio_core::project::{CreateRequest, LegalForm};
use fsip_studio_core::releases::{PlatformRelease, PlatformRow};

fn pe() -> Vec<u8> {
    let mut pe = vec![0u8; 0x100];
    pe[..2].copy_from_slice(b"MZ");
    pe[0x3c] = 0x80;
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
    pe
}

fn macho_universal() -> Vec<u8> {
    let mut f = vec![0u8; 48];
    f[..4].copy_from_slice(&0xcafe_babeu32.to_be_bytes());
    f[4..8].copy_from_slice(&2u32.to_be_bytes());
    f[8..12].copy_from_slice(&0x0100_0007u32.to_be_bytes());
    f[28..32].copy_from_slice(&0x0100_000cu32.to_be_bytes());
    f
}

fn elf_x64() -> Vec<u8> {
    let mut e = vec![0u8; 64];
    e[..4].copy_from_slice(b"\x7fELF");
    e[5] = 1;
    e[18..20].copy_from_slice(&0x3eu16.to_le_bytes());
    e
}

/// Shared game data (identical on all platforms, pseudo-random).
fn assets(n: usize) -> Vec<u8> {
    let mut x: u64 = 0x2545_f491_4f6c_dd1d;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x & 0xff) as u8
        })
        .collect()
}

fn builds(dir: &Path) -> (String, String, String) {
    let data = assets(3_000_000);
    // Windows: zip with a top-level folder.
    let zip = dir.join("game-windows.zip");
    {
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("Game/Game.exe", o).unwrap();
        w.write_all(&pe()).unwrap();
        w.start_file("Game/data/assets.pak", o).unwrap();
        w.write_all(&data).unwrap();
        w.finish().unwrap();
    }
    // macOS: .app-Bundle.
    let app = dir.join("Game.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(app.join("Contents/Resources/data")).unwrap();
    std::fs::write(app.join("Contents/MacOS/Game"), macho_universal()).unwrap();
    std::fs::write(app.join("Contents/Resources/data/assets.pak"), &data).unwrap();
    // Linux: tar.gz.
    let tgz = dir.join("game-linux.tar.gz");
    {
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&tgz).unwrap(),
            flate2::Compression::fast(),
        );
        let mut b = tar::Builder::new(gz);
        for (name, bytes, mode) in [
            ("game/game", elf_x64(), 0o755),
            ("game/data/assets.pak", data.clone(), 0o644),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(bytes.len() as u64);
            h.set_mode(mode);
            h.set_cksum();
            b.append_data(&mut h, name, bytes.as_slice()).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }
    (
        zip.display().to_string(),
        app.display().to_string(),
        tgz.display().to_string(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn platform_matrix_and_add_later() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = Studio::new(
        tmp.path().join("app"),
        Box::new(fsip_auth::store::MemoryStore::default()),
    );
    studio
        .create(CreateRequest {
            dir: tmp.path().join("store").display().to_string(),
            name: "Games".into(),
            origin: srv.base.trim_start_matches("http://").into(),
            publisher: String::new(),
            root_keys: 1,
            root_threshold: 1,
            passphrase: PASS.into(),
            remember: false,
            legal: LegalForm {
                name: "Alex Example".into(),
                country: "DE".into(),
                ..LegalForm::default()
            },
            fast_kdf: true,
        })
        .await
        .unwrap();
    studio
        .save_item(ItemForm {
            id: "de.games.game".into(),
            new: true,
            kind: "app".into(),
            name: "Game".into(),
            description: "A game for three platforms, with shared data.".into(),
            access: "free".into(),
            ..ItemForm::default()
        })
        .await
        .unwrap();
    studio
        .connect(&srv.admin_url(), &srv.pairing_code(), "Laptop")
        .await
        .unwrap();

    let in_dir = tmp.path().join("builds");
    std::fs::create_dir_all(&in_dir).unwrap();
    let (zip, app, tgz) = builds(&in_dir);

    // Three builds at once: detection per build.
    let found = studio
        .scan_builds(vec![zip.clone(), app.clone(), tgz.clone()])
        .await
        .unwrap();
    let found: Vec<_> = found.into_iter().map(Result::unwrap).collect();
    let t: Vec<(&str, &str)> = found
        .iter()
        .map(|b| (b.os.as_str(), b.arch.as_str()))
        .collect();
    assert_eq!(
        t,
        [("windows", "x64"), ("macos", "universal"), ("linux", "x64")]
    );
    assert!(found[0].unpacked && found[2].unpacked);
    assert_eq!(found[0].launch[0], "Game.exe");
    assert_eq!(found[1].launch[0], "Game.app/Contents/MacOS/Game");
    assert_eq!(found[2].launch[0], "game");

    // "Add platform later": publish macOS only first.
    let row = |b: &fsip_studio_core::builds::DetectedBuild| PlatformRow {
        os: b.os.clone(),
        arch: b.arch.clone(),
        path: b.path.clone(),
        launch: b.launch[0].clone(),
        shortcut: true,
        min_os: String::new(),
    };
    let r = studio
        .pack_platforms(PlatformRelease {
            item: "de.games.game".into(),
            version: "1.0.0".into(),
            changelog: "First version.".into(),
            rows: vec![PlatformRow {
                min_os: "11.0".into(),
                ..row(&found[1])
            }],
            ..PlatformRelease::default()
        })
        .await
        .unwrap();
    let seq = r[0].packed.as_ref().unwrap().seq;
    assert!(studio.publish(None).await.unwrap().report.ok);

    // Add Windows and Linux later: same seq, shared chunks.
    let r = studio
        .pack_platforms(PlatformRelease {
            item: "de.games.game".into(),
            version: "1.0.0".into(),
            rows: vec![row(&found[0]), row(&found[2])],
            ..PlatformRelease::default()
        })
        .await
        .unwrap();
    assert!(r.iter().all(|x| x.error.is_none()), "{r:?}");
    assert!(r.iter().all(|x| x.packed.as_ref().unwrap().seq == seq));
    let win = &r[0];
    let mac_share = win.shares.iter().find(|s| s.os == "macos").unwrap();
    assert!(mac_share.percent >= 50, "{:?}", win.shares);
    assert!(win.packed.as_ref().unwrap().reused_chunks > 0);
    let rows = studio.releases("de.games.game").await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].targets,
        ["macos/universal", "windows/x64", "linux/x64"]
    );
    assert!(studio.publish(None).await.unwrap().report.ok);

    // A new version; afterwards 1.0.0 can no longer be extended.
    studio
        .pack_platforms(PlatformRelease {
            item: "de.games.game".into(),
            version: "1.1.0".into(),
            rows: vec![row(&found[1])],
            ..PlatformRelease::default()
        })
        .await
        .unwrap();
    let e = studio
        .pack_platforms(PlatformRelease {
            item: "de.games.game".into(),
            version: "1.0.0".into(),
            rows: vec![PlatformRow {
                arch: "arm64".into(),
                ..row(&found[0])
            }],
            ..PlatformRelease::default()
        })
        .await
        .unwrap_err();
    assert_eq!(e.params["check"], "version_not_newest");

    // The client sees three platforms in 1.0.0.
    let core = client(&tmp.path().join("client"));
    let s = core.add_server(&srv.base).await.unwrap();
    let id: fsip_protocol::ServerId = s.id.parse().unwrap();
    core.sync(&id).await.unwrap();
}
