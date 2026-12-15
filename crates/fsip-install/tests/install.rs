//! Installation, helper and uninstallation on Linux with temporary folders.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use fsip_delivery::encode_chunk;
use fsip_install::command::RecordingRunner;
use fsip_install::dirs::UserDirs;
use fsip_install::helper::{HelperConfig, HelperRequest, InProcessHelper, handle};
use fsip_install::installer::SignedRelease;
use fsip_install::linux::LinuxPlatform;
use fsip_install::{InstallError, Installer, NoAdmin, StepContext, plan_steps};
use fsip_protocol::manifest::file_bucket;
use fsip_protocol::*;
use fsip_trust::testkit::TestServer;

struct Fixture {
    _tmp: tempfile::TempDir,
    home: std::path::PathBuf,
    sysroot: std::path::PathBuf,
    install: std::path::PathBuf,
    server: TestServer,
    manifest: ReleaseManifest,
    signed: SignedRelease,
}

fn build(files: &[(&str, &[u8])], steps: serde_json::Value) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let sysroot = tmp.path().join("sys");
    let install = tmp.path().join("apps/de.firma.tool");
    let mut buckets: BTreeMap<u8, Vec<ManifestEntry>> = BTreeMap::new();
    let mut size = 0;
    for (path, data) in files {
        let p = install.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        let (c, _) = encode_chunk(data, ChunkEncoding::Identity, None, 1).unwrap();
        size += data.len() as u64;
        buckets
            .entry(file_bucket(path))
            .or_default()
            .push(OpenTagged::Known(KnownEntry::File {
                path: (*path).into(),
                size: data.len() as u64,
                exec: Some(true),
                chunks: vec![c],
                component: None,
            }));
    }
    let mut parts = Vec::new();
    let mut refs = Vec::new();
    for (bucket, files) in buckets {
        let bytes = serde_json::to_vec(&ManifestPart { files }).unwrap();
        refs.push(PartRef {
            hash: Sha256Hash::of(&bytes),
            bucket,
        });
        parts.push(bytes);
    }
    let manifest: ReleaseManifest = serde_json::from_value(serde_json::json!({
        "item": "de.firma.tool", "seq": 7, "target": {"os": "linux", "arch": "x64"},
        "size": size, "parts": refs,
        "launch": [{"id": "default", "label": {"de": "Tool starten"}, "exec": "bin/tool",
                    "args": ["--mode", "a b"], "env": {"DE_FIRMA_TOOL_MODE": "1"}}],
        "install_steps": steps
    }))
    .unwrap();
    let server = TestServer::new();
    let signed_file = server.manifest(&manifest, false);
    let signed = SignedRelease {
        server_id: server.server_id,
        root_chain: vec![server.root1.file.clone()],
        manifest: signed_file.file,
        parts,
    };
    Fixture {
        _tmp: tmp,
        home,
        sysroot,
        install,
        server,
        manifest,
        signed,
    }
}

fn ctx(f: &Fixture) -> StepContext {
    StepContext {
        server_id: f.server.server_id,
        item: "de.firma.tool".into(),
        app_name: "Firma Tool".into(),
        install_dir: f.install.clone(),
        languages: vec!["de".into()],
        pathext: None,
        components: None,
    }
}

fn steps() -> serde_json::Value {
    serde_json::json!([
        {"type": "shortcut", "launch": "default", "desktop": true},
        {"type": "file_association", "extension": ".fbericht", "launch": "default"},
        {"type": "url_handler", "scheme": "de.firma.tool", "launch": "default"},
        {"type": "env_var", "name": "DE_FIRMA_TOOL_HOME", "value": "$HOME/x"},
        {"type": "service", "program": "bin/toolsvc", "start": "auto", "args": ["--port", "1"]}
    ])
}

fn platforms(
    f: &Fixture,
) -> (
    LinuxPlatform,
    Arc<RecordingRunner>,
    InProcessHelper<LinuxPlatform>,
    Arc<RecordingRunner>,
) {
    let dirs = UserDirs::under_home(f.home.clone(), None, None);
    let user_runner = Arc::new(RecordingRunner::default());
    let admin_runner = Arc::new(RecordingRunner::default());
    let user = LinuxPlatform::new(dirs.clone(), user_runner.clone());
    let admin = InProcessHelper {
        platform: LinuxPlatform::new(dirs, admin_runner.clone())
            .with_system_root(f.sysroot.clone()),
        config: HelperConfig::default(),
    };
    (user, user_runner, admin, admin_runner)
}

fn count_files(dir: &Path) -> usize {
    walk(dir).len()
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[test]
fn install_and_uninstall_with_helper() {
    let f = build(&[("bin/tool", b"tool"), ("bin/toolsvc", b"svc")], steps());
    let (user, user_runner, admin, admin_runner) = platforms(&f);
    let c = ctx(&f);
    let plan = plan_steps(&f.manifest, &c, &fsip_policy::Policy::default()).unwrap();
    let journal_path = f.home.join("journal.json");
    let inst = Installer::new(&user, &admin);
    let j = inst
        .install(&plan, &c, 7, Some(&f.signed), &journal_path)
        .unwrap();
    assert_eq!(j.entries.len(), 5);
    assert!(j.entries.last().unwrap().admin);

    let apps = f.home.join(".local/share/applications");
    let desktop: Vec<_> = walk(&apps);
    assert_eq!(desktop.len(), 3, "{desktop:?}");
    let main = std::fs::read_to_string(
        desktop
            .iter()
            .find(|p| p.to_string_lossy().ends_with("-default.desktop"))
            .unwrap(),
    )
    .unwrap();
    assert!(main.contains("Name=Tool starten"), "{main}");
    assert!(main.contains("Exec=env \"DE_FIRMA_TOOL_MODE=1\""), "{main}");
    assert!(main.contains("\"a b\""));
    let url = std::fs::read_to_string(
        desktop
            .iter()
            .find(|p| p.to_string_lossy().ends_with("-url.desktop"))
            .unwrap(),
    )
    .unwrap();
    assert!(url.contains("MimeType=x-scheme-handler/de.firma.tool;"));
    assert!(url.contains(" %u"));
    assert_eq!(count_files(&f.home.join("Desktop")), 1);
    let env = walk(&f.home.join(".config/environment.d"));
    assert_eq!(
        std::fs::read_to_string(&env[0]).unwrap(),
        "DE_FIRMA_TOOL_HOME=\\$HOME/x\n"
    );
    let units = walk(&f.sysroot.join("etc/systemd/system"));
    let unit = std::fs::read_to_string(&units[0]).unwrap();
    assert!(unit.contains("DynamicUser=yes"));
    assert!(!unit.contains("User=root"));
    assert!(
        admin_runner
            .calls()
            .iter()
            .any(|c| c.program == "systemctl" && c.args[0] == "enable")
    );
    assert!(
        user_runner
            .calls()
            .iter()
            .any(|c| c.program == "xdg-mime" && c.args[0] == "default")
    );

    // Uninstallation undoes everything.
    let rep = inst.uninstall(&journal_path).unwrap();
    assert_eq!(rep.undone, 5);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(count_files(&apps), 0);
    assert_eq!(count_files(&f.home.join("Desktop")), 0);
    assert_eq!(count_files(&f.home.join(".local/share/mime")), 0);
    assert_eq!(count_files(&f.sysroot), 0);
    assert!(!journal_path.exists());
    assert!(
        admin_runner
            .calls()
            .iter()
            .any(|c| c.program == "systemctl" && c.args[0] == "disable")
    );
}

#[test]
fn helper_rejects_tampered_program_and_rolls_back() {
    let f = build(&[("bin/tool", b"tool"), ("bin/toolsvc", b"svc")], steps());
    std::fs::write(f.install.join("bin/toolsvc"), b"boese").unwrap();
    let (user, _, admin, _) = platforms(&f);
    let c = ctx(&f);
    let plan = plan_steps(&f.manifest, &c, &fsip_policy::Policy::default()).unwrap();
    let jp = f.home.join("journal.json");
    let err = Installer::new(&user, &admin)
        .install(&plan, &c, 7, Some(&f.signed), &jp)
        .unwrap_err();
    assert!(
        matches!(err, InstallError::Helper(ref m) if m.contains("does not match")),
        "{err}"
    );
    // User steps were rolled back.
    assert_eq!(count_files(&f.home.join(".local/share/applications")), 0);
    assert_eq!(count_files(&f.home.join(".config")), 0);
    assert!(!jp.exists());
}

#[test]
fn helper_rejects_foreign_signatures_and_free_steps() {
    let f = build(&[("bin/tool", b"tool"), ("bin/toolsvc", b"svc")], steps());
    let (_, _, admin, _) = platforms(&f);
    let c = ctx(&f);
    // Manifest signed by a foreign server.
    let other = TestServer::new();
    let mut forged = f.signed.clone();
    forged.manifest = other.manifest(&f.manifest, false).file;
    let r = handle(
        &HelperRequest::apply(&forged, &c, &[4]),
        &admin.platform,
        &admin.config,
    );
    assert!(!r.ok);
    // Foreign root chain to the real server ID.
    let mut forged = f.signed.clone();
    forged.root_chain = vec![other.root1.file.clone()];
    let r = handle(
        &HelperRequest::apply(&forged, &c, &[4]),
        &admin.platform,
        &admin.config,
    );
    assert!(!r.ok);
    // Request a user step (index 0) as admin.
    let r = handle(
        &HelperRequest::apply(&f.signed, &c, &[0]),
        &admin.platform,
        &admin.config,
    );
    assert!(!r.ok && r.error.unwrap().contains("not an admin step"));
    // Undo only for admin actions with their own name.
    let undo = HelperRequest::Undo {
        entries: vec![fsip_install::JournalEntry {
            index: 0,
            step: "shortcut".into(),
            admin: true,
            undo: vec![fsip_install::Undo::RemoveFile {
                path: "/etc/passwd".into(),
            }],
        }],
    };
    assert!(!handle(&undo, &admin.platform, &admin.config).ok);
    let undo = HelperRequest::Undo {
        entries: vec![fsip_install::JournalEntry {
            index: 0,
            step: "service".into(),
            admin: true,
            undo: vec![fsip_install::Undo::RemoveService {
                name: "sshd".into(),
            }],
        }],
    };
    assert!(!handle(&undo, &admin.platform, &admin.config).ok);
}

#[test]
fn unsupported_steps_reject_before_first_step() {
    let f = build(
        &[("bin/tool", b"tool"), ("bin/srv", b"srv")],
        serde_json::json!([
            {"type": "shortcut", "launch": "default"},
            {"type": "firewall_rule", "program": "bin/srv", "protocol": "udp", "ports": [27015]}
        ]),
    );
    let (user, _, admin, _) = platforms(&f);
    let c = ctx(&f);
    let plan = plan_steps(&f.manifest, &c, &fsip_policy::Policy::default()).unwrap();
    let err = Installer::new(&user, &admin)
        .install(&plan, &c, 7, Some(&f.signed), &f.home.join("j.json"))
        .unwrap_err();
    assert!(matches!(err, InstallError::Unsupported { .. }), "{err}");
    assert_eq!(count_files(&f.home), 0);
    // Without a helper: admin steps are rejected up front.
    let f = build(&[("bin/tool", b"t"), ("bin/toolsvc", b"s")], steps());
    let (user, _, _, _) = platforms(&f);
    let c = ctx(&f);
    let plan = plan_steps(&f.manifest, &c, &fsip_policy::Policy::default()).unwrap();
    assert!(matches!(
        Installer::new(&user, &NoAdmin).install(&plan, &c, 7, None, &f.home.join("j.json")),
        Err(InstallError::Helper(_))
    ));
    assert_eq!(count_files(&f.home), 0);
}

#[test]
fn windows_and_macos_executors_issue_expected_commands() {
    use fsip_install::macos::MacPlatform;
    use fsip_install::platform::Platform;
    use fsip_install::windows::WindowsPlatform;
    let f = build(
        &[("bin/tool", b"tool")],
        serde_json::json!([
            {"type": "shortcut", "launch": "default"},
            {"type": "url_handler", "scheme": "de.firma.tool", "launch": "default"},
            {"type": "registry", "hive": "HKCU", "key": "Software\\Firma\\Tool",
             "name": "Mode", "value_type": "dword", "value": 3}
        ]),
    );
    let c = ctx(&f);
    let plan = plan_steps(&f.manifest, &c, &fsip_policy::Policy::default()).unwrap();
    // The recording reports every invocation as successful, including `reg query`.
    let runner = Arc::new(RecordingRunner::default());
    let win = WindowsPlatform::new(
        UserDirs::under_home(f.home.clone(), None, None),
        runner.clone(),
    );
    let mut undo = Vec::new();
    win.apply(&plan.steps[0], &c, &mut undo).unwrap();
    win.apply(&plan.steps[2], &c, &mut undo).unwrap();
    let calls = runner.calls();
    assert_eq!(calls[0].program, "powershell.exe");
    assert!(calls[0].env.iter().any(|(k, _)| k == "FSIP_TARGET"));
    assert!(
        !calls[0].args.iter().any(|a| a.contains("bin")),
        "paths never in the script text"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.program == "reg.exe" && c.args.contains(&"REG_DWORD".to_string()))
    );
    // url_handler: reg query reports "present" → rejected instead of overwritten.
    assert!(win.apply(&plan.steps[1], &c, &mut undo).is_err());
    for u in undo.iter().rev() {
        win.undo(u).unwrap();
    }
    let mac = MacPlatform::new(UserDirs::under_home(f.home.clone(), None, None), runner);
    assert!(mac.supports(&plan.steps[1].action).is_err());
    assert!(mac.supports(&plan.steps[2].action).is_err());
}
