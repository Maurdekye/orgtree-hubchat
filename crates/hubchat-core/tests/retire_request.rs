//! Retire `kind="request"` verification in Hubchat (docket
//! `retire-the-request-message-kind-mail-hub-rejects`):
//! - Historical incoming messages with `kind="request"` keep rendering as normal messages
//!   (ignoring any `meta.question` payload).
//! - `docs/question-kind-tags.md` documents the Mail hub 2.10.0 / Orgtree 4.12.0 retirement.

use hubchat_core::questions;
use serde_json::json;

#[test]
fn historical_request_mail_renders_as_normal_message() {
    let meta = json!({
        "question": { "options": ["Yes", "No"], "multiple": false },
        "fallback": [10, 34]
    });
    let body = "Old request text";
    let (shown, parsed) = questions::incoming(body, Some("request"), None, Some(&meta));
    assert_eq!(shown, body, "historical request message text stays untouched");
    assert!(parsed.question.is_none(), "historical request mail must not turn into a question card");
}

#[test]
fn question_kind_tags_doc_records_request_kind_retirement() {
    let doc = include_str!("../../../docs/question-kind-tags.md");
    assert!(
        doc.contains("2.10.0") && doc.contains("4.12.0") && doc.contains("retired"),
        "docs/question-kind-tags.md must record the Mail hub 2.10.0 / Orgtree 4.12.0 retirement of kind=\"request\""
    );
}
