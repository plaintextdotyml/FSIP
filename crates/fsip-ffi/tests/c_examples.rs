//! Builds `libfsip` (static), compiles the C examples (`examples/c/*.c`) and the
//! error-path test (`tests/c/fsip_test.c`) with `-Wall -Wextra -Werror` and runs
//! them: publish a mini store, verify offline, detect attacks, DPoP.
//! Also with `-fsanitize=address,undefined` if the compiler supports it.
//! Also checks that `include/fsip.h` contains all exported functions.
//!
//! The test builds the library itself (own target directory `target/ffi-c-test`, so
//! it does not wait on the lock of the running `cargo test`). `FSIP_FFI_STATICLIB`
//! skips the build; without a C compiler the test is skipped.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fsip_protocol::{PayloadKind, ServerManifest};
use fsip_trust::testkit::TestServer;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn workspace_dir() -> PathBuf {
    manifest_dir().join("../..")
}

/// `target/<profile>` from the test binary's path (`target/<profile>/deps/…`).
fn profile_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent().and_then(Path::parent).unwrap().to_path_buf()
}

fn staticlib_name() -> &'static str {
    if cfg!(target_env = "msvc") {
        "fsip.lib"
    } else {
        "libfsip.a"
    }
}

/// Builds the static library in its own target directory (incrementally) and returns the path.
fn build_staticlib() -> PathBuf {
    if let Some(p) = std::env::var_os("FSIP_FFI_STATICLIB") {
        return PathBuf::from(p);
    }
    let profile = profile_dir();
    let release = profile.file_name().is_some_and(|n| n == "release");
    let target_dir = profile.parent().unwrap().join("ffi-c-test");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut cmd = Command::new(cargo);
    cmd.arg("build")
        .arg("--manifest-path")
        .arg(manifest_dir().join("Cargo.toml"))
        .args(["-p", "fsip-ffi", "--lib", "--offline", "--target-dir"])
        .arg(&target_dir);
    if release {
        cmd.arg("--release");
    }
    if let Ok(j) = std::env::var("CARGO_BUILD_JOBS") {
        cmd.args(["-j", &j]);
    }
    let out = cmd.output().expect("start cargo");
    assert!(
        out.status.success(),
        "building the library failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    target_dir
        .join(if release { "release" } else { "debug" })
        .join(staticlib_name())
}

fn cc() -> Option<String> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    Command::new(&cc).arg("--version").output().ok().map(|_| cc)
}

fn compile(cc: &str, lib: &Path, src: &Path, exe: &Path, extra: &[&str]) {
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-g"])
        .args(extra)
        .arg(src)
        .arg("-I")
        .arg(manifest_dir().join("include"))
        .arg(lib)
        .arg("-o")
        .arg(exe);
    if cfg!(target_os = "linux") {
        cmd.args(["-lpthread", "-ldl", "-lm"]);
    } else if cfg!(target_os = "macos") {
        cmd.args(["-framework", "Security", "-framework", "CoreFoundation"]);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "compiling {} failed:\n{}",
        src.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn sanitizers_work(cc: &str, dir: &Path) -> bool {
    if !cfg!(target_os = "linux") || std::env::var_os("FSIP_NO_SANITIZE").is_some() {
        return false;
    }
    let src = dir.join("probe.c");
    std::fs::write(&src, "int main(void) { return 0; }\n").unwrap();
    let exe = dir.join("probe");
    Command::new(cc)
        .args(["-fsanitize=address,undefined", "-o"])
        .arg(&exe)
        .arg(&src)
        .status()
        .is_ok_and(|s| s.success())
        && Command::new(&exe).status().is_ok_and(|s| s.success())
}

fn run(exe: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .args(args)
        .env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .unwrap()
}

fn ok(o: &Output, what: &str) -> String {
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{what} failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    stdout
}

fn write_fixtures(dir: &Path) {
    let s = TestServer::new();
    std::fs::write(dir.join("root1.json"), &s.root1.file).unwrap();
    std::fs::write(dir.join("server_id.txt"), s.server_id.to_string()).unwrap();
    let mut m: ServerManifest = serde_json::from_slice(
        &std::fs::read(workspace_dir().join("schemas/examples/server-manifest.spec.json")).unwrap(),
    )
    .unwrap();
    m.id = s.server_id;
    m.expires = None;
    m.requires = vec!["core@1".into()];
    std::fs::write(
        dir.join("fsip.json"),
        s.target(PayloadKind::Server, &m).file,
    )
    .unwrap();
}

/// One run of all programs (normal or with sanitizers).
fn scenario(cc: &str, lib: &Path, dir: &Path, flags: &[&str]) {
    let ex = workspace_dir().join("examples/c");
    let bin = |n: &str| dir.join(n);
    compile(
        cc,
        lib,
        &manifest_dir().join("tests/c/fsip_test.c"),
        &bin("fsip_test"),
        flags,
    );
    for n in ["publish_minimal", "verify_store", "dpop_roundtrip"] {
        compile(cc, lib, &ex.join(format!("{n}.c")), &bin(n), flags);
    }

    let fixtures = dir.join("fixtures");
    std::fs::create_dir_all(&fixtures).unwrap();
    write_fixtures(&fixtures);
    let out = ok(
        &run(&bin("fsip_test"), &[fixtures.to_str().unwrap()]),
        "fsip_test",
    );
    assert!(out.contains("all good"));

    // Publish and verify offline.
    let store = dir.join("store");
    let out = ok(
        &run(&bin("publish_minimal"), &[store.to_str().unwrap()]),
        "publish_minimal",
    );
    let sid = out.trim().strip_prefix("server_id=").unwrap().to_owned();
    let verify = |args: &[&str]| {
        let mut a = vec![store.to_str().unwrap()];
        a.extend_from_slice(args);
        run(&bin("verify_store"), &a)
    };
    let out = ok(&verify(&["https://store.example", &sid]), "verify_store");
    assert!(out.contains("Result: OK"), "{out}");
    assert!(out.contains("\"chunks\":1"), "chunk verified: {out}");

    // Attacks: foreign server ID, foreign origin, swapped chunk,
    // tampered signature – each aborts.
    let foreign = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    assert!(!verify(&["https://store.example", foreign]).status.success());
    assert!(!verify(&["https://evil.example", &sid]).status.success());
    let chunks = store.join("fsip/chunks");
    let chunk = std::fs::read_dir(&chunks)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let orig = std::fs::read(&chunk).unwrap();
    std::fs::write(&chunk, b"swapped").unwrap();
    let o = verify(&["https://store.example", &sid]);
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stdout)
            .to_lowercase()
            .contains("hash"),
        "hash error in report"
    );
    std::fs::write(&chunk, &orig).unwrap();
    let ts = store.join("fsip/pub/timestamp.json");
    let ts_orig = std::fs::read_to_string(&ts).unwrap();
    std::fs::write(&ts, ts_orig.replace("\"sig\":\"", "\"sig\":\"A")).unwrap();
    let o = verify(&["https://store.example", &sid]);
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr)
            .to_lowercase()
            .contains("timestamp")
    );
    std::fs::write(&ts, ts_orig).unwrap();
    ok(
        &verify(&["https://store.example", &sid]),
        "verify_store after restore",
    );

    let out = ok(&run(&bin("dpop_roundtrip"), &[]), "dpop_roundtrip");
    assert!(out.contains("all checks passed"));
}

#[test]
fn c_examples_build_and_run() {
    let Some(cc) = cc() else {
        eprintln!("No C compiler found – test skipped.");
        return;
    };
    let lib = build_staticlib();
    assert!(lib.exists(), "static library missing: {}", lib.display());
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    scenario(&cc, &lib, &plain, &[]);
    if sanitizers_work(&cc, tmp.path()) {
        let san = tmp.path().join("san");
        std::fs::create_dir_all(&san).unwrap();
        scenario(
            &cc,
            &lib,
            &san,
            &["-fsanitize=address,undefined", "-fno-omit-frame-pointer"],
        );
    } else {
        eprintln!("Sanitizers not available – normal run only.");
    }
}

#[test]
fn header_declares_all_exports() {
    let header = std::fs::read_to_string(manifest_dir().join("include/fsip.h")).unwrap();
    let mut n = 0;
    let mut stack = vec![manifest_dir().join("src")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let src = std::fs::read_to_string(&p).unwrap();
            for line in src.lines() {
                let Some(rest) = line.split("extern \"C\" fn ").nth(1) else {
                    continue;
                };
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                assert!(
                    header.contains(&format!("{name}(")),
                    "{name} missing from include/fsip.h – run gen-header.sh"
                );
                n += 1;
            }
        }
    }
    assert!(n >= 90, "too few exports found: {n}");
}
