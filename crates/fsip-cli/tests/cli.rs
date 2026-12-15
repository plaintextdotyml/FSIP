//! The command line itself: passphrase via environment variable, exit codes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::{Command, Output};

fn fsip(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fsip"))
        .current_dir(cwd)
        .env("FSIP_PASSPHRASE", "cli-test")
        .arg("--no-prompt")
        .args(args)
        .output()
        .unwrap()
}

fn ok(o: &Output) -> String {
    assert!(
        o.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn end_to_end_via_binary() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::create_dir_all(d.join("build")).unwrap();
    std::fs::write(d.join("build/hello.txt"), "hallo").unwrap();
    std::fs::write(d.join("desc.md"), "# Hallo\n\nKurzer Text.\n").unwrap();
    std::fs::write(d.join("cl.md"), "- first release\n").unwrap();

    let init = ok(&fsip(
        d,
        &[
            "init",
            "proj",
            "--name",
            "CLI",
            "--origin",
            "store.example",
            "--kdf-memory-kib",
            "64",
            "--kdf-iterations",
            "1",
            "--fanout",
            "flat",
        ],
    ));
    assert!(init.contains("Server ID: sha256:"));
    let sid = init
        .lines()
        .find_map(|l| l.strip_prefix("Server ID: "))
        .unwrap()
        .to_owned();
    // A second init in the same folder: error.
    assert!(
        !fsip(d, &["init", "proj", "--name", "x", "--origin", "a.b"])
            .status
            .success()
    );

    ok(&fsip(
        d,
        &[
            "-C",
            "proj",
            "add",
            "--item",
            "de.cli.hallo",
            "--kind",
            "document",
            "--name",
            "Hallo",
            "--description",
            "desc.md",
        ],
    ));
    let rel = ok(&fsip(
        d,
        &[
            "-C",
            "proj",
            "release",
            "--item",
            "de.cli.hallo",
            "--version",
            "1",
            "--os",
            "any",
            "--arch",
            "any",
            "build",
            "--changelog",
            "cl.md",
        ],
    ));
    assert!(rel.contains("seq 1"));
    ok(&fsip(d, &["publish", "proj", "--out", "out"]));
    let v = ok(&fsip(d, &["verify", "out", "--server-id", &sid]));
    assert!(v.contains("Result: OK"), "{v}");
    ok(&fsip(d, &["renew", "proj", "--out", "out"]));
    ok(&fsip(d, &["-C", "proj", "keys", "list"]));

    // Wrong passphrase: error with a clear message.
    let bad = Command::new(env!("CARGO_BIN_EXE_fsip"))
        .current_dir(d)
        .env("FSIP_PASSPHRASE", "wrong")
        .args(["--no-prompt", "publish", "proj", "--out", "out"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("passphrase"));

    // Tampering → exit code 2.
    let items = d.join("out/fsip/pub/items");
    let f = std::fs::read_dir(&items)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&f, "{}").unwrap();
    let v = fsip(d, &["verify", "out"]);
    assert_eq!(v.status.code(), Some(2));
}
