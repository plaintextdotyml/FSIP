//! "Open with the default app" and "Show in folder": only files in the own
//! install folder, no programs, no types from the block list.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::path::Path;

use fsip_client_core::ClientError;
use fsip_client_core::files::{OpenOutcome, OpenRefusal, check_openable, openable_files};
use fsip_client_core::install::InstallOptions;
use fsip_client_core::testkit::{TestStore, test_core};
use fsip_protocol::ServerId;
use serde_json::json;

type Core = fsip_client_core::ClientCore<fsip_client_core::net::dir::DirTransport>;

const APP: &[u8] = b"#!/bin/sh\nexit 0\n";

/// Item with a program (first file), manual and LIESMICH.
async fn installed(tmp: &Path, files: &[(&str, &[u8])]) -> (Core, ServerId, std::path::PathBuf) {
    let net = tmp.join("net");
    let mut s = TestStore::new(&net, "store.example");
    s.add_item("de.x.doc", "Docs", &[("linux", "x64")], json!({}));
    s.add_release("de.x.doc", 1, "1", files, json!([]), None, None);
    s.publish();
    let (core, _) = test_core(&tmp.join("client"), &net, fsip_policy::Policy::default()).unwrap();
    let id: ServerId = core
        .add_server("store.example")
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    core.sync(&id).await.unwrap();
    let lib = core
        .install(&id, "de.x.doc", &InstallOptions::default())
        .await
        .unwrap();
    (core, id, lib.install_dir.into())
}

fn refusal(e: ClientError) -> OpenRefusal {
    match e {
        ClientError::OpenRefused(r) => r,
        other => panic!("expected refusal, got {other}"),
    }
}

#[tokio::test]
async fn opens_main_entry_and_lists_only_documents() {
    let tmp = tempfile::tempdir().unwrap();
    let (core, id, dir) = installed(
        tmp.path(),
        &[
            ("bin/start", APP),
            ("LIESMICH.txt", b"Hallo"),
            ("doc/manual.pdf", b"%PDF-1.7"),
            ("setup.EXE", b"not a real program"),
        ],
    )
    .await;
    // Program (execute bit + #!) and blocked extension do not appear.
    assert_eq!(
        core.content_files(&id, "de.x.doc").unwrap(),
        vec!["LIESMICH.txt", "doc/manual.pdf"]
    );
    // Main entry per the rule: LIESMICH in the top folder.
    assert_eq!(
        core.open_content(&id, "de.x.doc", None).unwrap(),
        OpenOutcome::Opened {
            path: "LIESMICH.txt".into()
        }
    );
    assert_eq!(
        core.open_content(&id, "de.x.doc", Some("doc/manual.pdf"))
            .unwrap(),
        OpenOutcome::Opened {
            path: "doc/manual.pdf".into()
        }
    );
    // Without a unique main entry the user decides.
    std::fs::remove_file(dir.join("LIESMICH.txt")).unwrap();
    std::fs::write(dir.join("notes.md"), b"# Notizen").unwrap();
    assert_eq!(
        core.open_content(&id, "de.x.doc", None).unwrap(),
        OpenOutcome::Choose {
            files: vec!["notes.md".into(), "doc/manual.pdf".into()]
        }
    );
    // Show folder: only the own install folder.
    let shown = core.reveal_install_dir(&id, "de.x.doc").unwrap();
    assert_eq!(Path::new(&shown), dir.as_path());
    assert!(core.reveal_install_dir(&id, "de.x.fremd").is_err());
}

#[tokio::test]
async fn refuses_programs_blocklist_and_path_escapes() {
    let tmp = tempfile::tempdir().unwrap();
    let (core, id, dir) = installed(
        tmp.path(),
        &[
            ("bin/start", APP),
            ("help.txt", b"Help"),
            ("tool.sh", b"echo"),
        ],
    )
    .await;
    let open = |p: &str| core.open_content(&id, "de.x.doc", Some(p));
    // Launch program: only via "Launch".
    assert_eq!(
        refusal(open("bin/start").unwrap_err()),
        OpenRefusal::ExecutableBit
    );
    // Block list (spec §7), case-insensitive.
    assert_eq!(
        refusal(open("tool.sh").unwrap_err()),
        OpenRefusal::BlockedExtension(".sh".into())
    );
    for (name, ext) in [
        ("x.AppImage", ".appimage"),
        ("x.desktop", ".desktop"),
        ("x.deb", ".deb"),
        ("x.LNK", ".lnk"),
    ] {
        std::fs::write(dir.join(name), b"x").unwrap();
        assert_eq!(
            refusal(open(name).unwrap_err()),
            OpenRefusal::BlockedExtension(ext.into()),
            "{name}"
        );
    }
    // Program with a harmless name: detected by its content.
    std::fs::write(dir.join("image.png"), b"\x7fELF\x02\x01").unwrap();
    assert_eq!(
        refusal(open("image.png").unwrap_err()),
        OpenRefusal::ProgramContent
    );
    // Folders are not files.
    assert_eq!(refusal(open("bin").unwrap_err()), OpenRefusal::NotAFile);
    // `..` and absolute paths already fail the path check.
    assert!(matches!(
        open("../x.txt").unwrap_err(),
        ClientError::Delivery(_)
    ));
    assert!(matches!(
        open("/etc/passwd").unwrap_err(),
        ClientError::Delivery(_)
    ));
    // Link pointing outside.
    let outside = tmp.path().join("secret.txt");
    std::fs::write(&outside, b"secret").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, dir.join("link.txt")).unwrap();
        assert_eq!(refusal(open("link.txt").unwrap_err()), OpenRefusal::Outside);
        std::os::unix::fs::symlink(tmp.path(), dir.join("out")).unwrap();
        assert_eq!(
            refusal(open("out/secret.txt").unwrap_err()),
            OpenRefusal::Outside
        );
        // Links are not listed in the selection.
        assert_eq!(openable_files(&dir).unwrap(), vec!["help.txt"]);
    }
    // Missing file.
    assert!(matches!(
        open("missing.txt").unwrap_err(),
        ClientError::NotFound(_)
    ));
    // A document stays allowed.
    assert_eq!(
        open("help.txt").unwrap(),
        OpenOutcome::Opened {
            path: "help.txt".into()
        }
    );
    // Windows: extensions from PATHEXT.
    assert_eq!(
        refusal(check_openable(&dir.join("help.txt"), Some(".COM;.TXT")).unwrap_err()),
        OpenRefusal::SystemExecutable(".txt".into())
    );
}
