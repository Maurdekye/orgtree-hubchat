//! Red/green contract tests for Hubchat's Options attachment through the real
//! `hubchat-web` Shell (`hc_send`, `hc_draft_answers`/`hc_set_draft_answers`, `hc_cancel_message`).

use std::sync::Arc;

use hubchat_core::store::Store;
use hubchat_web::shell::{Shell, Sink};
use serde_json::{json, Value};

async fn signed_in_shell() -> Arc<Shell> {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let sink: Sink = Arc::new(|_, _| {});
    let sh = Shell::open(store, sink, "Test browser", None).unwrap();
    sh.call("hc_create_identity", &json!({ "id": "alex", "name": "Alex" })).await.unwrap();
    sh
}

#[tokio::test]
async fn hc_send_stores_question_options_and_refuses_invalid_option_counts() {
    let sh = signed_in_shell().await;
    // 0-option plain question
    sh.call("hc_send", &json!({
        "msg": {
            "id": "q-open",
            "peer": "pat.111111",
            "body": "Any blockers?",
            "kind": "question",
            "reply_to": null
        }
    })).await.unwrap();
    let open_msg = sh.call("hc_message", &json!({ "id": "q-open" })).await.unwrap();
    assert_eq!(open_msg["kind"], "question");
    assert!(open_msg.get("question").is_none() || open_msg["question"].is_null());

    // 2-10 preset options question
    sh.call("hc_send", &json!({
        "msg": {
            "id": "q-opts",
            "peer": "pat.111111",
            "body": "Which window?",
            "kind": "question",
            "reply_to": null,
            "question": { "options": ["Tonight", "Monday"], "multiple": true }
        }
    })).await.unwrap();
    let opts_msg = sh.call("hc_message", &json!({ "id": "q-opts" })).await.unwrap();
    assert_eq!(opts_msg["kind"], "question");
    assert_eq!(opts_msg["question"], json!({ "options": ["Tonight", "Monday"], "multiple": true }));

    // 1 option must be refused cleanly
    let err = sh.call("hc_send", &json!({
        "msg": {
            "id": "q-bad-1",
            "peer": "pat.111111",
            "body": "One option?",
            "kind": "question",
            "reply_to": null,
            "question": { "options": ["Only one"], "multiple": false }
        }
    })).await;
    assert!(err.is_err(), "1 option must be refused, got {err:?}");

    // Duplicate (case-insensitive) options must be refused cleanly
    let dup = sh.call("hc_send", &json!({
        "msg": {
            "id": "q-bad-dup",
            "peer": "pat.111111",
            "body": "Dup?",
            "kind": "question",
            "reply_to": null,
            "question": { "options": ["Yes", "yes"], "multiple": false }
        }
    })).await;
    assert!(dup.is_err(), "duplicate options must be refused, got {dup:?}");

    // Non-question message carrying `question` options must be refused
    let wrong_kind = sh.call("hc_send", &json!({
        "msg": {
            "id": "q-bad-kind",
            "peer": "pat.111111",
            "body": "Not a question",
            "kind": null,
            "reply_to": null,
            "question": { "options": ["A", "B"], "multiple": false }
        }
    })).await;
    assert!(wrong_kind.is_err(), "question options without kind=question must be refused");

    sh.shutdown();
}

#[tokio::test]
async fn draft_answers_persists_draft_question_and_unsend_restores_question_card() {
    let sh = signed_in_shell().await;

    // 1. DraftAnswers persists draft_question even when replies and picks are empty
    sh.call("hc_set_draft_answers", &json!({
        "peer": "pat.111111",
        "answers": {
            "replies": [],
            "picks": {},
            "draft_question": { "options": ["Beta", "Stable"], "multiple": true }
        }
    })).await.unwrap();
    let got = sh.call("hc_draft_answers", &json!({ "peer": "pat.111111" })).await.unwrap();
    assert_eq!(
        got["draft_question"],
        json!({ "options": ["Beta", "Stable"], "multiple": true }),
        "draft_question must round-trip through hc_set_draft_answers / hc_draft_answers: {got}"
    );

    // Clearing draft_question clears the row when replies and picks are empty
    sh.call("hc_set_draft_answers", &json!({
        "peer": "pat.111111",
        "answers": { "replies": [], "picks": {} }
    })).await.unwrap();
    assert_eq!(sh.call("hc_draft_answers", &json!({ "peer": "pat.111111" })).await.unwrap(), Value::Null);

    // 2. Unsending a queued outgoing question restores kind + question
    sh.call("hc_send", &json!({
        "msg": {
            "id": "q-unsend",
            "peer": "pat.111111",
            "body": "Ship tonight?",
            "kind": "question",
            "reply_to": null,
            "question": { "options": ["Yes", "No"], "multiple": false }
        }
    })).await.unwrap();
    let draft = sh.call("hc_cancel_message", &json!({ "id": "q-unsend" })).await.unwrap();
    assert_eq!(draft["kind"], "question");
    assert_eq!(draft["question"], json!({ "options": ["Yes", "No"], "multiple": false }));
    assert_eq!(draft["body"], "Ship tonight?");

    sh.shutdown();
}
