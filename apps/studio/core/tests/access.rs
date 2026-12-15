//! Store → Access, Community (level 2) and Moderation through the Studio core against a
//! real server: create an area, assign content, create a link, publish, unlock in the
//! client; text feedback only after a confirmed checklist (audit log);
//! moderation queue and templates.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::*;
use fsip_protocol::ServerId;
use fsip_studio_core::access::LinkForm;
use fsip_studio_core::community::CommunityForm;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn areas_checklist_and_moderation() {
    let tmp = tempfile::tempdir().unwrap();
    let srv = start_server(tmp.path()).await;
    let studio = new_store(tmp.path(), &srv, "access").await;
    save_item(&studio, "de.indie.open", "Open Game", "For everyone").await;
    save_item(&studio, "de.indie.bonus", "Patron Bonus", "Link only").await;

    // Area of tier "static", assign content.
    let v = studio
        .access_create("patrons", "Patrons", "static")
        .await
        .unwrap();
    assert_eq!(v.spaces.len(), 1);
    assert_eq!(v.spaces[0].tier, "static");
    let v = studio
        .access_place("de.indie.bonus", "patrons")
        .await
        .unwrap();
    let placed = v.items.iter().find(|i| i.id == "de.indie.bonus").unwrap();
    assert_eq!(placed.place, "patrons");
    assert!(
        studio
            .access_place("de.does.not.exist", "patrons")
            .await
            .is_err()
    );
    assert!(
        studio
            .access_create("Patrons", "x", "static")
            .await
            .is_err()
    );

    // Custom passphrase that is too weak: rejected with field.
    let weak = studio
        .access_link(LinkForm {
            space: "patrons".into(),
            passphrase_mode: "own".into(),
            passphrase: "short".into(),
            ..LinkForm::default()
        })
        .await
        .unwrap_err();
    assert_eq!(weak.params["field"], "passphrase");
    let link = studio
        .access_link(LinkForm {
            space: "patrons".into(),
            label: "Tier 2".into(),
            passphrase_mode: "none".into(),
            ..LinkForm::default()
        })
        .await
        .unwrap();
    assert!(link.link.starts_with("fsip://") && link.passphrase.is_none());
    let v = studio.access().await.unwrap();
    let row = &v.spaces[0].links[0];
    assert_eq!(row.label, "Tier 2");
    // The list does not know the secret.
    let secret = link.link.split('#').nth(1).unwrap();
    assert!(!serde_json::to_string(&v).unwrap().contains(secret));

    // Leak check without findings, then publish.
    let leak = studio.access_leak_check().await.unwrap();
    assert!(leak.ok, "{leak:?}");
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);

    // Client: publicly only "Open Game"; after the link, its own section.
    let core = client(&tmp.path().join("client"));
    let s = core.add_server(&srv.base).await.unwrap();
    let id: ServerId = s.id.parse().unwrap();
    core.sync(&id).await.unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    assert!(view.unlocked.is_empty());
    let plan = core.link_push(&link.link).unwrap().unwrap();
    core.link_unlock_space(&plan.id, None).await.unwrap();
    let view = core.store_view(&id, false).await.unwrap();
    assert_eq!(view.unlocked.len(), 1);
    assert_eq!(view.unlocked[0].items[0].item_id, "de.indie.bonus");

    // Revoke the link (with key rotation), publish: a new client no longer gets
    // in with the old link.
    let v = studio.access_revoke(&link.locator, true).await.unwrap();
    assert!(v.spaces[0].links[0].revoked);
    assert_eq!(v.spaces[0].epoch, 2);
    let o = studio.publish(None).await.unwrap();
    assert!(o.report.ok, "{:?}", o.report);
    let late = client(&tmp.path().join("client-late"));
    late.add_server(&srv.base).await.unwrap();
    late.sync(&id).await.unwrap();
    let plan = late.link_push(&link.link).unwrap().unwrap();
    let e = late.link_unlock_space(&plan.id, None).await.unwrap_err();
    assert!(format!("{e:?}").contains("link_invalid"), "{e:?}");

    // Text feedback: not without the checklist, yes with it (and in the audit log).
    let form = CommunityForm {
        enabled: true,
        scale: "stars".into(),
        review_text: "optional".into(),
        ..CommunityForm::default()
    };
    let e = studio.set_community(form.clone()).await.unwrap_err();
    assert_eq!(e.code, "duties_required");
    assert_eq!(studio.community().await.unwrap().review_text, "none");
    let mut ok = form.clone();
    ok.confirmed = fsip_admin::proto::DUTIES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let v = studio.set_community(ok).await.unwrap();
    assert_eq!(v.review_text, "optional");
    assert_eq!(v.replies, "publisher", "store replies, not everyone's");
    assert!(v.duties.is_some());
    // Afterwards the form is enough without confirming again.
    studio.set_community(form).await.unwrap();
    let audit = studio.audit().await.unwrap();
    assert!(
        serde_json::to_string(&audit)
            .unwrap()
            .contains("feedback.duties"),
        "entry in the audit log"
    );

    // Moderation: empty queue, templates, required fields.
    let q = studio
        .moderation_queue(Some("reported".into()))
        .await
        .unwrap();
    assert_eq!(q["entries"].as_array().unwrap().len(), 0);
    let tpl = studio.moderation_templates().await.unwrap();
    assert!(tpl.len() >= 4);
    let mut mine = tpl.clone();
    mine[0].name = "Spam \u{202e}".into();
    let saved = studio.moderation_templates_set(mine).await.unwrap();
    assert_eq!(saved[0].name, "Spam");
    let e = studio
        .moderation_decide(
            "e-unknown",
            fsip_studio_core::moderation::DecisionForm {
                action: "removed".into(),
                ground: "terms".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.params["field"], "reference");
    let stats = studio.moderation_stats().await.unwrap();
    assert!(
        stats["csv"]
            .as_str()
            .unwrap()
            .starts_with("metric,key,value\n")
    );
}
