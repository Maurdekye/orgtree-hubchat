//! Question cards and multi-reply over the hub (docs/question-cards.md): the
//! `meta` a message carries, checked before anything trusts it (the hub only
//! passes it on), and the plain-text lines older clients read instead.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const MAX_OPTIONS: usize = 10;
/// Characters in one option's label.
pub const MAX_LABEL: usize = 100;
pub const MAX_REPLIES: usize = 50;
/// Characters in a message id a multi-reply names.
pub const MAX_ID: usize = 200;
/// The most one message's `meta` may hold, serialized (the hub's limit).
pub const META_MAX: usize = 4096;
/// Hubs that carry `meta` list this in /healthz.
pub const FEATURE: &str = "meta";
/// Characters of a quoted message's first line in the plain-text version.
const QUOTE_CHARS: usize = 120;

/// A question card's preset options: pick one, or (multiple) one or more.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestionMeta {
    pub options: Vec<String>,
    #[serde(default)]
    pub multiple: bool,
}

/// The options one message picked on one card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    pub picked: Vec<String>,
}

/// What a message keeps of its `meta` (the `meta` column), every part
/// checked. Flattened into the message the UI gets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    /// A multi-reply: every message it answers, oldest first (reply_to is the first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
    /// The body's plain-text part (byte range), kept so a long body fetched
    /// later is shown without it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<(usize, usize)>,
    /// Dual plain-text ranges (Hubchat 1.8.0): reply prefix + options suffix
    /// when a question with preset options also replies to messages or carries
    /// picked card answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<(usize, usize)>,
    /// A forwarded message's mark (forward.rs): who wrote the original, as a
    /// hash only this device's address book can read, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<crate::forward::ForwardMeta>,
}

impl Meta {
    pub fn is_empty(&self) -> bool {
        self.replies.is_empty()
            && self.question.is_none()
            && self.answers.is_empty()
            && self.fallback.is_none()
            && self.fallbacks.is_empty()
            && self.forward.is_none()
    }

    pub fn has_fallback(&self) -> bool {
        self.fallback.is_some() || !self.fallbacks.is_empty()
    }

    /// The column's value: None when there is nothing to keep.
    pub fn stored(&self) -> Option<String> {
        (!self.is_empty()).then(|| serde_json::to_string(self).unwrap_or_default())
    }

    /// Read the column back; anything unreadable counts as nothing.
    pub fn load(s: Option<&str>) -> Meta {
        s.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
    }
}

/// What the UI asks a message to answer, beside NewOutgoing: the messages it
/// replies to (oldest first) and the options picked on cards among them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyMeta {
    #[serde(default)]
    pub replies: Vec<String>,
    #[serde(default)]
    pub answers: Vec<Answer>,
}

fn label_ok(l: &str) -> bool {
    let n = l.chars().count();
    (1..=MAX_LABEL).contains(&n) && l.trim() == l && !l.chars().any(char::is_control)
}

fn id_ok(s: &str) -> bool {
    (1..=MAX_ID).contains(&s.chars().count()) && !s.chars().any(char::is_control)
}

/// A card's options, if they keep every rule; else None (a free-response card).
pub fn check_question(v: &Value) -> Option<QuestionMeta> {
    let opts = v.get("options")?.as_array()?;
    if !(2..=MAX_OPTIONS).contains(&opts.len()) {
        return None;
    }
    let options: Vec<String> = opts
        .iter()
        .map(|o| o.as_str().filter(|l| label_ok(l)).map(str::to_owned))
        .collect::<Option<_>>()?;
    let mut seen = std::collections::HashSet::new();
    if !options.iter().all(|o| seen.insert(o.to_lowercase())) {
        return None;
    }
    let multiple = match v.get("multiple") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return None,
    };
    Some(QuestionMeta { options, multiple })
}

/// Validate and normalize an outgoing question card's preset options (matching
/// `check_question` and Orgtree's `net_cards::options`).
pub fn validate_question(q: &QuestionMeta) -> std::result::Result<QuestionMeta, String> {
    if q.options.len() < 2 {
        return Err("Add at least 2 options, or remove options to send an open question.".into());
    }
    if q.options.len() > MAX_OPTIONS {
        return Err(format!("A question can have at most {MAX_OPTIONS} options."));
    }
    let mut options = Vec::with_capacity(q.options.len());
    let mut seen = std::collections::HashSet::new();
    for raw in &q.options {
        let trimmed = raw.trim();
        let n = trimmed.chars().count();
        if n == 0 {
            return Err("Options cannot be empty.".into());
        }
        if n > MAX_LABEL {
            return Err(format!("Each option can be at most {MAX_LABEL} characters."));
        }
        if trimmed.chars().any(char::is_control) {
            return Err("Options must be single-line text without control characters.".into());
        }
        if !seen.insert(trimmed.to_lowercase()) {
            return Err("Options must be different.".into());
        }
        options.push(trimmed.to_owned());
    }
    Ok(QuestionMeta { options, multiple: q.multiple })
}

/// A multi-reply's ids: 2-50 different ones, the first being reply_to; else none.
fn check_replies(v: &Value, reply_to: Option<&str>) -> Vec<String> {
    let Some(a) = v.as_array() else { return vec![] };
    let mut out: Vec<String> = Vec::new();
    for x in a {
        let Some(s) = x.as_str().filter(|s| id_ok(s)) else { return vec![] };
        if !out.iter().any(|o| o == s) {
            out.push(s.to_owned());
        }
    }
    if out.len() < 2 || out.len() > MAX_REPLIES || reply_to != Some(out[0].as_str()) {
        return vec![];
    }
    out
}

/// Picks on cards this message replies to, one entry per card; whether the
/// labels are that card's own is for whoever holds the card to check.
fn check_answers(v: &Value, set: &[String]) -> Vec<Answer> {
    let Some(a) = v.as_array() else { return vec![] };
    let mut out: Vec<Answer> = Vec::new();
    for e in a.iter().take(MAX_REPLIES) {
        let Some(q) = e.get("question").and_then(Value::as_str) else { continue };
        let Some(p) = e.get("picked").and_then(Value::as_array) else { continue };
        if !set.iter().any(|s| s == q) || out.iter().any(|x| x.question == q) {
            continue;
        }
        let mut picked: Vec<String> = Vec::new();
        for l in p {
            match l.as_str().filter(|l| label_ok(l)) {
                Some(l) if !picked.iter().any(|x| x == l) => picked.push(l.to_owned()),
                Some(_) => {}
                None => {
                    picked.clear();
                    break;
                }
            }
        }
        if !picked.is_empty() && picked.len() <= MAX_OPTIONS {
            out.push(Answer { question: q.to_owned(), picked });
        }
    }
    out
}

fn check_fallback(v: &Value) -> Option<(usize, usize)> {
    let a = v.as_array().filter(|a| a.len() == 2)?;
    let (s, e) = (usize::try_from(a[0].as_u64()?).ok()?, usize::try_from(a[1].as_u64()?).ok()?);
    (s <= e).then_some((s, e))
}

fn check_fallbacks(v: &Value) -> Vec<(usize, usize)> {
    let Some(a) = v.as_array() else { return vec![] };
    if !(1..=2).contains(&a.len()) {
        return vec![];
    }
    let mut out = Vec::with_capacity(a.len());
    for item in a {
        let Some(r) = check_fallback(item) else { return vec![] };
        out.push(r);
    }
    if out.len() == 2 && out[0].1 > out[1].0 {
        return vec![];
    }
    out
}

/// The list a card with these options carries after its question, as
/// Orgtree writes it: all a card's plain-text part may be.
pub(crate) fn options_text(q: &QuestionMeta) -> String {
    let mut s = String::from(if q.multiple { "\n\nPick one or more:" } else { "\n\nPick one:" });
    for (i, o) in q.options.iter().enumerate() {
        s.push_str(&format!("\n{}. {o}", i + 1));
    }
    s
}

/// Whether `prefix` is exactly what `outgoing` writes before a reply's text
/// for what was accepted of it: for each message it answers, in order, a
/// quote line, then `Answer: ` and the picks accepted for it, or `Skipped`
/// (a reply with no text, nothing picked on that message).
fn reply_prefix_ok(prefix: &str, set: &[&str], answers: &[Answer], no_text: bool) -> bool {
    let mut lines = prefix.split_inclusive('\n').peekable();
    for id in set {
        let quote = lines.next().and_then(|l| l.strip_prefix(crate::engine::QUOTE_PREFIX)).and_then(|l| l.strip_suffix('\n'));
        if quote.is_none_or(|q| q.chars().count() > QUOTE_CHARS) {
            return false;
        }
        match answers.iter().find(|a| a.question == *id) {
            Some(a) => {
                if lines.next() != Some(format!("Answer: {}\n", a.picked.join(", ")).as_str()) {
                    return false;
                }
            }
            None => {
                if no_text && lines.peek() == Some(&"Skipped\n") {
                    lines.next();
                }
            }
        }
    }
    lines.next().is_none()
}

fn reply_set<'a>(reply_to: Option<&'a str>, meta: &'a Meta) -> Vec<&'a str> {
    match reply_to {
        Some(first) if meta.replies.is_empty() => vec![first],
        Some(_) => meta.replies.iter().map(String::as_str).collect(),
        None => vec![],
    }
}

/// Whether `body` may be shown without the range a sender named as its
/// plain-text part: only when that text is exactly what the accepted `meta`
/// shows instead (a card's options after its question, a reply's quote, pick
/// and skip lines before its text). What arrives is untrusted, so anything
/// else, such as a list whose card was refused, stays readable.
#[cfg(test)]
fn fallback_ok(body: &str, (s, e): (usize, usize), reply_to: Option<&str>, meta: &Meta) -> bool {
    if e > body.len() || !body.is_char_boundary(s) || !body.is_char_boundary(e) {
        return false;
    }
    let suffix = e == body.len() && meta.question.as_ref().is_some_and(|q| body[s..] == options_text(q));
    let prefix = s == 0
        && reply_to.is_some()
        && reply_prefix_ok(&body[..e], &reply_set(reply_to, meta), &meta.answers, e == body.len());
    suffix || prefix
}

struct ResolvedFallbacks {
    prefix_end: Option<usize>,
    content_end: usize,
    kept: Vec<(usize, usize)>,
}

/// Validate one or two fallback ranges against `body` and accepted `meta`,
/// checking suffix first and then prefix against `content_end` so empty-text
/// `Skipped` prefixes validate cleanly before an options suffix while tampered
/// text always remains visible.
fn resolve_fallbacks(body: &str, reply_to: Option<&str>, meta: &Meta, candidates: &[(usize, usize)]) -> ResolvedFallbacks {
    let mut content_end = body.len();
    let mut prefix_end = None;
    let mut kept = Vec::new();
    match candidates {
        [] => {}
        &[r] => {
            let is_suffix = r.1 == body.len()
                && body.is_char_boundary(r.0)
                && meta.question.as_ref().is_some_and(|q| body[r.0..] == options_text(q));
            if is_suffix {
                content_end = r.0;
                kept.push(r);
            } else {
                let is_prefix = r.0 == 0
                    && r.1 <= body.len()
                    && body.is_char_boundary(r.1)
                    && reply_to.is_some()
                    && reply_prefix_ok(&body[..r.1], &reply_set(reply_to, meta), &meta.answers, r.1 == body.len());
                if is_prefix {
                    prefix_end = Some(r.1);
                    kept.push(r);
                } else if r.1 > body.len() && (meta.question.is_some() || reply_to.is_some()) {
                    kept.push(r);
                }
            }
        }
        &[p, s] => {
            let mut deferred_suffix_start = None;
            let mut kept_suffix = None;
            if let Some(q) = meta.question.as_ref() {
                if s.1 == body.len() && body.is_char_boundary(s.0) && body[s.0..] == options_text(q) {
                    content_end = s.0;
                    kept_suffix = Some(s);
                } else if s.1 > body.len() {
                    deferred_suffix_start = Some(s.0);
                    kept_suffix = Some(s);
                }
            }
            let mut kept_prefix = None;
            if p.0 == 0 && reply_to.is_some() {
                if p.1 <= content_end && body.is_char_boundary(p.1) {
                    let no_text = (p.1 == content_end && deferred_suffix_start.is_none())
                        || deferred_suffix_start == Some(p.1);
                    if reply_prefix_ok(&body[..p.1], &reply_set(reply_to, meta), &meta.answers, no_text) {
                        prefix_end = Some(p.1);
                        kept_prefix = Some(p);
                    }
                } else if p.1 > body.len() {
                    kept_prefix = Some(p);
                }
            }
            if let Some(kp) = kept_prefix {
                kept.push(kp);
            }
            if let Some(ks) = kept_suffix {
                kept.push(ks);
            }
        }
        _ => {}
    }
    ResolvedFallbacks { prefix_end, content_end, kept }
}

/// The text a received body shows: without its plain-text part when `meta`
/// names one that stands for it, else without the one quote line a reply
/// carries. A forward shows without its plain first line and nothing else
/// goes: it answers nothing.
pub fn shown(body: &str, reply_to: Option<&str>, meta: &Meta) -> String {
    if let Some(n) = crate::forward::head_of(meta.forward.as_ref(), body) {
        return body[n..].to_owned();
    }
    let candidates: Vec<(usize, usize)> = if !meta.fallbacks.is_empty() {
        meta.fallbacks.clone()
    } else {
        meta.fallback.into_iter().collect()
    };
    let resolved = resolve_fallbacks(body, reply_to, meta, &candidates);
    if let Some(p_end) = resolved.prefix_end {
        return body[p_end..resolved.content_end].to_owned();
    }
    let slice = &body[..resolved.content_end];
    match reply_to {
        Some(_) => crate::engine::strip_quote(slice).to_owned(),
        None => slice.to_owned(),
    }
}

/// A received message as Hubchat keeps it: the text it shows and what of its
/// `meta` passed the checks (each part on its own). A plain-text range is
/// kept only when it stands for that `meta`, or when it reaches past a long
/// body's preview of a card or a reply, to be checked again once the whole
/// body is here.
pub fn incoming(body: &str, kind: Option<&str>, reply_to: Option<&str>, meta: Option<&Value>) -> (String, Meta) {
    let Some(v) = meta.filter(|v| v.is_object()) else {
        return (shown(body, reply_to, &Meta::default()), Meta::default());
    };
    let replies = v.get("replies").map(|r| check_replies(r, reply_to)).unwrap_or_default();
    let set: Vec<String> = if replies.is_empty() { reply_to.map(str::to_owned).into_iter().collect() } else { replies.clone() };
    let mut m = Meta {
        question: if kind == Some("question") { v.get("question").and_then(check_question) } else { None },
        answers: v.get("answers").map(|a| check_answers(a, &set)).unwrap_or_default(),
        replies,
        fallback: None,
        fallbacks: Vec::new(),
        forward: v.get("forward").and_then(crate::forward::check),
    };
    let raw_fallbacks = v.get("fallbacks").map(check_fallbacks).unwrap_or_default();
    let candidates: Vec<(usize, usize)> = if !raw_fallbacks.is_empty() {
        raw_fallbacks
    } else {
        v.get("fallback").and_then(check_fallback).into_iter().collect()
    };
    let resolved = resolve_fallbacks(body, reply_to, &m, &candidates);
    if resolved.kept.len() == 2 {
        m.fallbacks = resolved.kept;
    } else if let Some(&one) = resolved.kept.first() {
        m.fallback = Some(one);
    }
    (shown(body, reply_to, &m), m)
}

/// One message a reply answers, as its sender holds it.
pub struct Quoted<'a> {
    pub id: &'a str,
    /// Its text (the first line is quoted).
    pub body: &'a str,
    /// A question card (kind "question") that a reply without text and pick skips (a voice note answers it).
    pub card: bool,
}

/// The body and `meta` a reply goes out with (docs/question-cards.md): a
/// `> ` line per message it answers, `Answer: …` after a card it picked
/// options on, `Skipped` after a card it answers with no text and no pick,
/// then the text. A single plain reply keeps the one-line form older Hubchat
/// reads, with no `meta`; `meta` also stays home on a hub without it.
pub fn outgoing(text: &str, quoted: &[Quoted], answers: &[Answer], hub_meta: bool) -> (String, Option<Value>) {
    outgoing_with_question(text, quoted, answers, None, hub_meta)
}

/// The body and `meta` a message goes out with when it may carry replies,
/// picked answers, and/or outgoing preset question options (Hubchat 1.8.0).
pub fn outgoing_with_question(
    text: &str,
    quoted: &[Quoted],
    answers: &[Answer],
    question: Option<&QuestionMeta>,
    hub_meta: bool,
) -> (String, Option<Value>) {
    let mut prefix = String::new();
    let mut extra = false;
    for q in quoted {
        let line: String = q.body.lines().next().unwrap_or("").chars().take(QUOTE_CHARS).collect();
        prefix.push_str(crate::engine::QUOTE_PREFIX);
        prefix.push_str(&line);
        prefix.push('\n');
        if let Some(a) = answers.iter().find(|a| a.question == q.id) {
            prefix.push_str("Answer: ");
            prefix.push_str(&a.picked.join(", "));
            prefix.push('\n');
            extra = true;
        } else if q.card && text.is_empty() {
            prefix.push_str("Skipped\n");
            extra = true;
        }
    }
    let suffix = question.map(options_text).unwrap_or_default();
    let body = format!("{prefix}{text}{suffix}");
    if !hub_meta {
        return (body, None);
    }
    let Some(q) = question else {
        if quoted.is_empty() || (quoted.len() < 2 && !extra) {
            return (body, None);
        }
        let mut m = serde_json::Map::new();
        if quoted.len() > 1 {
            m.insert("replies".into(), json!(quoted.iter().map(|q| q.id).collect::<Vec<_>>()));
        }
        if !answers.is_empty() {
            m.insert("answers".into(), json!(answers));
        }
        m.insert("fallback".into(), json!([0, prefix.len()]));
        return (body, Some(Value::Object(m)));
    };
    let mut m = serde_json::Map::new();
    let mut q_obj = serde_json::Map::new();
    q_obj.insert("options".into(), json!(q.options));
    if q.multiple {
        q_obj.insert("multiple".into(), json!(true));
    }
    m.insert("question".into(), Value::Object(q_obj));
    let s_start = prefix.len() + text.len();
    let s_end = body.len();
    if quoted.is_empty() {
        m.insert("fallback".into(), json!([s_start, s_end]));
    } else {
        if quoted.len() > 1 {
            m.insert("replies".into(), json!(quoted.iter().map(|q| q.id).collect::<Vec<_>>()));
        }
        if !answers.is_empty() {
            m.insert("answers".into(), json!(answers));
        }
        m.insert("fallback".into(), json!([0, prefix.len()]));
        m.insert("fallbacks".into(), json!([[0, prefix.len()], [s_start, s_end]]));
    }
    (body, Some(Value::Object(m)))
}

/// Whether a reply's `meta` fits the hub's limit (checked before it is
/// queued, so the composer can say so): the largest it can become.
pub fn fits(r: &ReplyMeta) -> bool {
    fits_with_question(r, None)
}

pub fn fits_with_question(r: &ReplyMeta, q: Option<&QuestionMeta>) -> bool {
    let mut m = serde_json::Map::new();
    if !r.replies.is_empty() {
        m.insert("replies".into(), json!(r.replies));
    }
    if !r.answers.is_empty() {
        m.insert("answers".into(), json!(r.answers));
    }
    if let Some(q) = q {
        let mut q_obj = serde_json::Map::new();
        q_obj.insert("options".into(), json!(q.options));
        if q.multiple {
            q_obj.insert("multiple".into(), json!(true));
        }
        m.insert("question".into(), Value::Object(q_obj));
        m.insert("fallback".into(), json!([u32::MAX, u32::MAX]));
        m.insert("fallbacks".into(), json!([[0, u32::MAX], [u32::MAX, u32::MAX]]));
    } else {
        m.insert("fallback".into(), json!([0, u32::MAX]));
    }
    serde_json::to_vec(&Value::Object(m)).map(|b| b.len() <= META_MAX).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_keeps_only_options_that_follow_every_rule() {
        let ok = json!({"options": ["Beta", "Stable"], "multiple": true});
        assert_eq!(check_question(&ok), Some(QuestionMeta { options: vec!["Beta".into(), "Stable".into()], multiple: true }));
        assert!(!check_question(&json!({"options": ["Beta", "Stable"]})).unwrap().multiple);
        for bad in [
            json!({"options": ["only one"]}),
            json!({"options": ["a", "A"]}),
            json!({"options": ["a", " b"]}),
            json!({"options": ["a", "b\nc"]}),
            json!({"options": ["a", ""]}),
            json!({"options": ["a", 2]}),
            json!({"options": ["a", "b"], "multiple": "yes"}),
            json!({"options": (0..11).map(|i| i.to_string()).collect::<Vec<_>>()}),
            json!({"options": ["a", "x".repeat(101)]}),
        ] {
            assert_eq!(check_question(&bad), None, "{bad}");
        }
    }

    #[test]
    fn untrusted_meta_is_checked_part_by_part() {
        let meta = json!({
            "question": {"options": ["Yes", "No"]},
            "replies": ["a", "b", "a"],
            "answers": [{"question": "b", "picked": ["Yes", "Yes"]}, {"question": "zz", "picked": ["Yes"]}, {"question": "a", "picked": [3]}],
            "fallback": [0, 4],
        });
        // a question meta on something that isn't a question is ignored
        let (body, m) = incoming("> x\nhi", None, Some("a"), Some(&meta));
        assert_eq!(body, "hi");
        assert_eq!(m.question, None);
        assert_eq!(m.replies, vec!["a".to_string(), "b".into()]);
        assert_eq!(m.answers, vec![Answer { question: "b".into(), picked: vec!["Yes".into()] }]);
        // replies whose first isn't reply_to don't count; answers then only for reply_to
        let (_, m) = incoming("> x\nhi", None, Some("b"), Some(&meta));
        assert!(m.replies.is_empty());
        assert_eq!(m.answers, vec![Answer { question: "b".into(), picked: vec!["Yes".into()] }]);
        // not an object: the old one-line quote rule
        assert_eq!(incoming("> x\nhi", None, Some("a"), Some(&json!([1]))).0, "hi");
    }

    #[test]
    fn the_plain_text_part_goes_only_when_it_fits() {
        let body = "Which one?\n\nPick one:\n1. A\n2. B";
        let at = body.find("\n\nPick").unwrap();
        let card = json!({"question": {"options": ["A", "B"]}, "fallback": [at, body.len()]});
        let (text, m) = incoming(body, Some("question"), None, Some(&card));
        assert_eq!(text, "Which one?");
        assert_eq!(m.question.unwrap().options.len(), 2);
        // a range in the middle, past the end or inside a character is ignored
        let m = Meta { question: Some(QuestionMeta { options: vec!["A".into(), "B".into()], multiple: false }), ..Default::default() };
        for (b, r) in [(body, (1, at)), (body, (at, body.len() + 1)), ("é", (0, 1))] {
            assert!(!fallback_ok(b, r, None, &m) && !fallback_ok(b, r, Some("a"), &m), "{b:?} {r:?}");
        }
        // a long body's preview keeps the range for when the whole body is here,
        // and only then does the list go
        let (preview, m) = incoming("Which one?", Some("question"), None, Some(&card));
        assert_eq!((preview.as_str(), m.fallback), ("Which one?", Some((at, body.len()))));
        assert_eq!(shown(body, None, &m), "Which one?");
    }

    #[test]
    fn a_long_body_is_checked_again_once_whole() {
        // a long reply: the range is checked against the preview, then again
        // against the whole body
        let full = format!("> q\n> r\n{}", "x".repeat(100));
        let (preview, m) = incoming(&full[..20], None, Some("q"), Some(&json!({"replies": ["q", "r"], "fallback": [0, 8]})));
        assert_eq!((preview.as_str(), m.fallback), (&full[8..20], Some((0, 8))));
        assert_eq!(shown(&full, Some("q"), &m), &full[8..]);
        // a range the whole body doesn't bear out stays: the old quote rule
        let other = format!("> q\nhello\n{}", "x".repeat(100));
        assert_eq!(shown(&other, Some("q"), &m), crate::engine::strip_quote(&other));
        // a card's list beyond the preview: it goes only if it is the list
        let card = format!("{}?\n\nPick one:\n1. A\n2. B", "Q".repeat(50));
        let at = card.find("\n\nPick").unwrap();
        let (_, m) = incoming(&card[..20], Some("question"), None, Some(&json!({"question": {"options": ["A", "B"]}, "fallback": [at, card.len()]})));
        assert_eq!(shown(&card, None, &m), &card[..at]);
        let edited = card.replace("2. B", "2. C");
        assert_eq!(shown(&edited, None, &m), edited);
        // a preview of a refused card, or of a message that is neither a
        // card nor a reply, keeps no range, so the whole body shows it all
        let (_, m) = incoming("Q?", Some("question"), None, Some(&json!({"question": {"options": ["a", "A"]}, "fallback": [2, 30]})));
        assert_eq!(m, Meta::default());
        let (_, m) = incoming("Hi", None, None, Some(&json!({"fallback": [2, 30]})));
        assert_eq!(m, Meta::default());
    }

    #[test]
    fn a_reply_writes_what_older_clients_read() {
        let q = |id, body, card| Quoted { id, body, card };
        // one plain reply: the old form, no meta
        assert_eq!(outgoing("ok", &[q("a", "first\nsecond", false)], &[], true), ("> first\nok".to_string(), None));
        // answers, a skip and a multi-reply in one message
        let picks = vec![Answer { question: "c1".into(), picked: vec!["Beta".into()] }];
        let (body, meta) = outgoing("", &[q("c1", "Which channel?", true), q("c2", "Anything else?", true), q("m", "hello", false)], &picks, true);
        assert_eq!(body, "> Which channel?\nAnswer: Beta\n> Anything else?\nSkipped\n> hello\n");
        let meta = meta.unwrap();
        assert_eq!(meta["replies"], json!(["c1", "c2", "m"]));
        assert_eq!(meta["answers"], json!([{"question": "c1", "picked": ["Beta"]}]));
        assert_eq!(meta["fallback"], json!([0, body.len()]));
        // what the receiver makes of it: no text, the same replies and picks
        let (text, m) = incoming(&body, None, Some("c1"), Some(&meta));
        assert_eq!(text, "");
        assert_eq!(m.replies.len(), 3);
        assert_eq!(m.answers, picks);
        // a single skip carries meta, so "Skipped" isn't read as the answer's text
        let (body, meta) = outgoing("", &[q("c2", "Anything else?", true)], &[], true);
        assert_eq!(incoming(&body, None, Some("c2"), meta.as_ref()).0, "");
        // a hub without meta gets the plain text only
        assert_eq!(outgoing("", &[q("c2", "Anything else?", true)], &[], false), ("> Anything else?\nSkipped\n".into(), None));
        // a skip line follows only an empty reply to a card
        assert_eq!(outgoing("no", &[q("c2", "Anything else?", true)], &[], true).0, "> Anything else?\nno");
    }

    #[test]
    fn a_reply_meta_must_fit_the_hub() {
        assert!(fits(&ReplyMeta { replies: vec!["a".repeat(32); 50], answers: vec![] }));
        let big = Answer { question: "q".repeat(32), picked: (0..10).map(|i| format!("{i}{}", "x".repeat(99))).collect() };
        assert!(!fits(&ReplyMeta { replies: vec![], answers: vec![big; 5] }));
    }

    #[test]
    fn outgoing_question_options_roundtrip_and_validate() {
        let q = |id, body, card| Quoted { id, body, card };
        // Validation parity (trims, Unicode scalar count, duplicates, control chars)
        let ok = validate_question(&QuestionMeta {
            options: vec!["  🚀".repeat(1).trim().into(), "🚀".repeat(100)],
            multiple: true,
        })
        .unwrap();
        assert_eq!(ok.options[0], "🚀");
        assert_eq!(ok.options[1].chars().count(), 100);
        assert!(validate_question(&QuestionMeta { options: vec!["one".into()], multiple: false }).is_err());
        assert!(validate_question(&QuestionMeta { options: vec!["a".into(), "A".into()], multiple: false }).is_err());
        assert!(validate_question(&QuestionMeta { options: vec!["a".into(), "b\nc".into()], multiple: false }).is_err());
        assert!(validate_question(&QuestionMeta { options: vec!["a".into(), "🚀".repeat(101)], multiple: false }).is_err());

        // Standalone 2-10 options (multi-byte Unicode body & labels): single fallback only, identical to Orgtree
        let card = QuestionMeta { options: vec!["🚀 Tonight".into(), "📅 Monday".into()], multiple: false };
        let (body, meta) = outgoing_with_question("מה עדיף? 🤔", &[], &[], Some(&card), true);
        let meta = meta.unwrap();
        assert!(meta.get("fallbacks").is_none(), "standalone options omit fallbacks: {meta}");
        assert!(meta["question"].get("multiple").is_none(), "multiple=false omitted");
        let (shown_text, parsed) = incoming(&body, Some("question"), None, Some(&meta));
        assert_eq!(shown_text, "מה עדיף? 🤔");
        assert_eq!(parsed.question, Some(card.clone()));
        assert!(parsed.has_fallback());

        // Empty text + file/sketch + standalone 2-10 options
        let (empty_body, empty_meta) = outgoing_with_question("", &[], &[], Some(&card), true);
        let (empty_shown, empty_parsed) = incoming(&empty_body, Some("question"), None, empty_meta.as_ref());
        assert_eq!(empty_shown, "");
        assert_eq!(empty_parsed.question, Some(card.clone()));

        // Dual-range: 2-10 options + multi-reply + picked answer
        let picks = vec![Answer { question: "q1".into(), picked: vec!["Yes".into()] }];
        let multi_card = QuestionMeta { options: vec!["Alpha".into(), "Beta".into()], multiple: true };
        let (dual_body, dual_meta) = outgoing_with_question(
            "Next step?",
            &[q("q1", "Approve?", true), q("m2", "Notes", false)],
            &picks,
            Some(&multi_card),
            true,
        );
        let dual_meta = dual_meta.unwrap();
        assert!(dual_meta.get("fallbacks").is_some(), "dual-range emits fallbacks");
        assert!(dual_meta.get("fallback").is_some(), "dual-range emits prefix fallback for <=1.7.6 compat");
        let (dual_shown, dual_parsed) = incoming(&dual_body, Some("question"), Some("q1"), Some(&dual_meta));
        assert_eq!(dual_shown, "Next step?");
        assert_eq!(dual_parsed.question, Some(multi_card.clone()));
        assert_eq!(dual_parsed.replies, vec!["q1", "m2"]);
        assert_eq!(dual_parsed.answers, picks);
        assert!(dual_parsed.has_fallback());

        // Hubchat <= 1.7.6 degradation: stripping `fallbacks` leaves `fallback` + `question` readable
        let mut legacy_meta = dual_meta.clone();
        legacy_meta.as_object_mut().unwrap().remove("fallbacks");
        let (legacy_shown, legacy_parsed) = incoming(&dual_body, Some("question"), Some("q1"), Some(&legacy_meta));
        assert!(legacy_shown.contains("Next step?") && legacy_shown.contains("1. Alpha"));
        assert_eq!(legacy_parsed.question, Some(multi_card.clone()));

        // Hub without `meta` feature omits meta and keeps readable plain-text suffix
        let (no_meta_body, no_meta) = outgoing_with_question("Pick?", &[], &[], Some(&card), false);
        assert!(no_meta.is_none());
        assert!(no_meta_body.contains("Pick one:\n1. 🚀 Tonight\n2. 📅 Monday"));

        // META_MAX check catches giant 4-byte Unicode options
        let giant = QuestionMeta {
            options: (0..10).map(|i| format!("{i}{}", "🚀".repeat(99))).collect(),
            multiple: true,
        };
        assert!(!fits_with_question(&ReplyMeta::default(), Some(&giant)));
    }
}
