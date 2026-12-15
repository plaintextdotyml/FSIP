//! "Upload now": uploaded but not published → invisible to clients, and
//! no public file (timestamp, snapshot, catalog, release list,
//! product page) names the manifest hash. "Publish" then only switches over.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::ServerId;

const ITEM: &str = "de.test.snake";

fn public_metadata(dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let s = p.display().to_string();
        if p.is_dir() {
            if !s.ends_with("/manifests") && !s.ends_with("/chunks") {
                public_metadata(&p, out);
            }
        } else {
            out.push((s, std::fs::read(&p).unwrap()));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploaded_but_invisible() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "store").await;
    save_item(&studio, ITEM, "Snake", "Schlange").await;
    add_release(&studio, tmp.path(), ITEM, "1.0.0", "stable").await;
    studio.publish(None).await.unwrap();

    let seq = add_release(&studio, tmp.path(), ITEM, "1.1.0", "stable").await;
    let rows = studio.releases(ITEM).await.unwrap();
    assert_eq!(rows[0].state, "local");
    assert_eq!(rows[1].state, "published");
    let up = studio.upload_release(ITEM, seq).await.unwrap();
    assert!(up.uploaded >= 3, "{up:?}");
    assert_eq!(studio.releases(ITEM).await.unwrap()[0].state, "uploaded");
    // A second time: nothing left to upload.
    assert_eq!(studio.upload_release(ITEM, seq).await.unwrap().uploaded, 0);

    // Client: still 1.0.0.
    let core = client(&tmp.path().join("client"));
    let id: ServerId = core
        .add_server(&srv.base)
        .await
        .unwrap()
        .id
        .parse()
        .unwrap();
    assert_eq!(
        client_view(&core, &id, ITEM).await.unwrap().1.as_deref(),
        Some("1.0.0")
    );
    // No public file names the new manifest hash.
    let hex = up.manifests[0].trim_start_matches("sha256:").to_owned();
    let mut meta = Vec::new();
    public_metadata(&tmp.path().join("srv"), &mut meta);
    assert!(meta.len() > 5);
    for (name, bytes) in &meta {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(&hex), "{name} names the manifest");
        // Not base64-wrapped in the signed envelope either.
        if let Ok(env) = fsip_protocol::Envelope::from_slice(bytes) {
            let payload = env.payload_bytes().unwrap();
            assert!(!String::from_utf8_lossy(&payload).contains(&hex), "{name}");
        }
    }

    // Publishing only switches over: no new chunks.
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok);
    assert_eq!(o.uploaded_chunks, 0);
    assert_eq!(studio.releases(ITEM).await.unwrap()[0].state, "published");
    assert_eq!(
        client_view(&core, &id, ITEM).await.unwrap().1.as_deref(),
        Some("1.1.0")
    );
}
