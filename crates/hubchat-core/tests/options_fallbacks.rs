//! Decision-3 dual-range `meta.fallbacks` & single-reply+options tests for Hubchat 1.8.0.
//! Compiles against base v1.7.6 (dedc2f5) using only `questions::incoming` / `questions::shown`,
//! failing red on the missing dual-range stripping and single-reply+suffix quote stripping.

use hubchat_core::questions::{incoming, shown};
use serde_json::json;

#[test]
fn dual_range_fallbacks_strip_both_reply_prefix_and_options_suffix() {
    let body = "> Q1\nAnswer: Yes\n> M2\nWhich rollout window?\n\nPick one or more:\n1. Tonight\n2. Monday";
    let p_end = body.find("Which rollout").unwrap();
    let s_start = body.find("\n\nPick one").unwrap();
    let meta = json!({
        "question": { "options": ["Tonight", "Monday"], "multiple": true },
        "replies": ["q1", "m2"],
        "answers": [{ "question": "q1", "picked": ["Yes"] }],
        "fallback": [0, p_end],
        "fallbacks": [[0, p_end], [s_start, body.len()]],
    });
    let (text, parsed) = incoming(body, Some("question"), Some("q1"), Some(&meta));
    assert_eq!(text, "Which rollout window?");
    assert_eq!(parsed.question.as_ref().unwrap().options, vec!["Tonight", "Monday"]);
    assert!(parsed.question.as_ref().unwrap().multiple);
    assert_eq!(parsed.replies, vec!["q1", "m2"]);
    assert_eq!(parsed.answers.len(), 1);
    assert_eq!(parsed.answers[0].picked, vec!["Yes"]);
}

#[test]
fn dual_range_fallbacks_allow_empty_text_with_skipped_prefix_and_options_suffix() {
    // Decision 2B + Decision 3: file/sketch attached, empty text, replying to open card without pick,
    // AND attaching 2-10 options. `no_text` must check `prefix_end == suffix_start`, not `body.len()`.
    let body = "> Open question\nSkipped\n\n\nPick one:\n1. Approve\n2. Changes";
    let p_end = body.find("\n\nPick one:").unwrap();
    let meta = json!({
        "question": { "options": ["Approve", "Changes"] },
        "fallback": [0, p_end],
        "fallbacks": [[0, p_end], [p_end, body.len()]],
    });
    let (text, parsed) = incoming(body, Some("question"), Some("q-open"), Some(&meta));
    assert_eq!(text, "");
    assert_eq!(parsed.question.as_ref().unwrap().options, vec!["Approve", "Changes"]);
}

#[test]
fn single_reply_plus_suffix_only_fallback_strips_both_quote_and_options() {
    let body = "> Hello there\nWhich color?\n\nPick one:\n1. Red\n2. Blue";
    let s_start = body.find("\n\nPick one:").unwrap();
    let meta = json!({
        "question": { "options": ["Red", "Blue"] },
        "fallback": [s_start, body.len()],
    });
    let (text, parsed) = incoming(body, Some("question"), Some("m1"), Some(&meta));
    assert_eq!(text, "Which color?");
    assert_eq!(parsed.question.as_ref().unwrap().options, vec!["Red", "Blue"]);
}

#[test]
fn long_body_dual_range_preview_strips_prefix_now_and_suffix_once_whole() {
    let q_body = "x".repeat(120);
    let full = format!("> q1\nAnswer: Beta\n> m2\n{q_body}\n\nPick one:\n1. Yes\n2. No");
    let p_end = full.find(&q_body).unwrap();
    let s_start = full.find("\n\nPick one:").unwrap();
    let meta = json!({
        "question": { "options": ["Yes", "No"] },
        "replies": ["q1", "m2"],
        "answers": [{ "question": "q1", "picked": ["Beta"] }],
        "fallback": [0, p_end],
        "fallbacks": [[0, p_end], [s_start, full.len()]],
    });
    let preview = &full[..p_end + 30];
    let (shown_preview, stored_meta) = incoming(preview, Some("question"), Some("q1"), Some(&meta));
    assert_eq!(shown_preview, &q_body[..30], "prefix strips immediately in preview");
    assert_eq!(shown(&full, Some("q1"), &stored_meta), q_body, "both prefix and suffix strip once whole body arrives");
}

#[test]
fn untrusted_dual_range_fallbacks_never_hide_tampered_text() {
    // Tampered suffix (does not match options_text) must stay visible even when prefix is valid.
    let tampered_suffix = "> q1\nAnswer: Beta\nReal question\n\nPick one:\n1. Fake\n2. List";
    let p_end = tampered_suffix.find("Real question").unwrap();
    let s_start = tampered_suffix.find("\n\nPick one:").unwrap();
    let meta_bad_suffix = json!({
        "question": { "options": ["Yes", "No"] },
        "answers": [{ "question": "q1", "picked": ["Beta"] }],
        "fallback": [0, p_end],
        "fallbacks": [[0, p_end], [s_start, tampered_suffix.len()]],
    });
    let (text, _) = incoming(tampered_suffix, Some("question"), Some("q1"), Some(&meta_bad_suffix));
    assert_eq!(text, "Real question\n\nPick one:\n1. Fake\n2. List");

    // Tampered Skipped before non-empty text + valid options suffix: Skipped MUST NOT be stripped.
    let tampered_skip = "> q1\nSkipped\nReal answer\n\nPick one:\n1. Yes\n2. No";
    let p_end2 = tampered_skip.find("Real answer").unwrap();
    let s_start2 = tampered_skip.find("\n\nPick one:").unwrap();
    let meta_bad_skip = json!({
        "question": { "options": ["Yes", "No"] },
        "fallback": [0, p_end2],
        "fallbacks": [[0, p_end2], [s_start2, tampered_skip.len()]],
    });
    let (text2, _) = incoming(tampered_skip, Some("question"), Some("q1"), Some(&meta_bad_skip));
    assert_eq!(text2, "Skipped\nReal answer");
}
