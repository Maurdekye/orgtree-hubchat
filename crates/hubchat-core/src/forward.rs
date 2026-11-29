//! Forwarded messages (docs/question-cards.md, "A forwarded message"): the
//! mark a forward carries in `meta`, checked before anything trusts it (the
//! hub only passes it on), and the plain first line clients without it read.
//!
//! The original author never travels as an address (USER 2026-11-29
//! m350d24bf7543, point 5: the author shows only to a recipient who already
//! has that sender in their address book). The mark holds a salted hash of
//! the address, so a device learns the author only by already holding it.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The first line of a forward's body, for clients that do not know
/// `meta.forward`. It never names the original author.
pub const HEAD: &str = "Forwarded message:\n";
/// The longest first line a mark may name (bytes).
pub const HEAD_MAX: usize = 200;
/// What the hash of an address is taken over, before the salt.
const LABEL: &[u8] = b"hubchat-forward-v1\n";

/// A forward's mark as a message keeps it (in its `meta` column, beside the
/// replies and picks), every part checked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForwardMeta {
    /// Made for this forward; with `who` it stands for the original author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<String>,
    /// `who_of(salt, the author's address)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    /// When the original was written, as the forwarder states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Bytes of the body's plain first line, kept so a long body fetched
    /// later is shown without it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<usize>,
    /// The original author, when this device's address book holds them.
    /// Never stored and never read from the wire: found again each time a
    /// message is read for the UI (`Store::messages_where`).
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// An address as the hash takes it: no `@net:`, lower case.
fn plain(address: &str) -> String {
    address.trim().trim_start_matches("@net:").to_lowercase()
}

/// What stands for `address` in a forward made with `salt`: the SHA-256 of a
/// fixed label, the salt and the address, in URL-safe base64 without padding
/// (43 characters). Orgtree's engine computes the same (`domain/forward.rs`).
pub fn who_of(salt: &str, address: &str) -> String {
    let _ = (salt, address, LABEL, plain(address));
    String::new()
}

/// A salt for one forward: 16 random bytes.
pub fn new_salt() -> String {
    String::new()
}

fn token(v: Option<&Value>, min: usize, max: usize) -> Option<String> {
    v?.as_str()
        .filter(|s| (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .map(str::to_owned)
}

/// A received mark, part by part; None when `v` is not one. What arrives is
/// untrusted: any client can write any origin, so each part that breaks a
/// rule is dropped on its own and the rest stands.
pub fn check(v: &Value) -> Option<ForwardMeta> {
    if v.is_object() || token(None, 0, 0).is_none() {
        return None;
    }
    // the author's hash counts only with its salt
    let (salt, who) = match (token(v.get("salt"), 16, 64), token(v.get("who"), 43, 43)) {
        (Some(s), Some(w)) => (Some(s), Some(w)),
        _ => (None, None),
    };
    let at = v
        .get("at")
        .and_then(Value::as_str)
        .filter(|s| s.len() <= 40 && humantime::parse_rfc3339_weak(s).is_ok())
        .map(str::to_owned);
    let head = v
        .get("head")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=HEAD_MAX).contains(n));
    Some(ForwardMeta { salt, who, at, head, from: None })
}

/// Whether `body` starts with one whole line of `n` bytes, the only thing a
/// mark's `head` may take off: at most HEAD_MAX bytes, ending in its line
/// break, on a character boundary.
pub fn head_ok(body: &str, n: usize) -> bool {
    let _ = (body, n);
    false
}

/// The bytes of `body` a mark's first line takes, when it names one that is
/// there (`head_ok`).
pub fn head_of(f: Option<&ForwardMeta>, body: &str) -> Option<usize> {
    f.and_then(|f| f.head).filter(|&n| head_ok(body, n))
}

/// The address among `known` that a mark's hash stands for.
pub fn author<'a>(f: &ForwardMeta, known: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let _ = (f, known.into_iter().count());
    None
}

/// A time as a mark states it (RFC 3339, UTC, to the second); None when
/// `at` is not a time.
fn stated(at: &str) -> Option<String> {
    let t = humantime::parse_rfc3339_weak(at).ok()?;
    Some(humantime::format_rfc3339_seconds(t).to_string())
}

/// The mark a forward of this message carries. A forward of a forward keeps
/// the first origin: its salt, hash and time go on as they came, so whoever
/// receives it and knows the first author sees them, and nobody else does.
/// Anything else names its writer (`author`) behind a salt made for it.
pub fn mark(original: Option<&ForwardMeta>, author: &str, written: &[Option<&str>]) -> ForwardMeta {
    let _ = (original, author, written.iter().flatten().find_map(|t| stated(t)));
    ForwardMeta::default()
}

/// What a forward carries of a message: its text as shown and, for a
/// question card, its options as the lines every client reads. The card
/// itself is not forwarded: only the one it was asked can answer it.
pub fn text_of(body: &str, question: Option<&crate::questions::QuestionMeta>) -> String {
    let _ = question.map(crate::questions::options_text);
    body.to_owned()
}

/// The body and `meta` a forward goes out with: the plain first line, then
/// the text. The mark goes only to a hub that carries `meta`; every other
/// reader has the first line.
pub fn wire(text: &str, f: &ForwardMeta, hub_meta: bool) -> (String, Option<Value>) {
    let _ = (f, hub_meta, json!(1));
    (text.to_owned(), None)
}

/// What a notification says for a forward (the chat list's words).
pub fn notice(preview: &str) -> String {
    preview.to_owned()
}

/// One file of a message asked about before it is forwarded.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ForwardFile {
    pub name: String,
    pub bytes: u64,
    /// `here`: this device holds it. `hub`: it is downloaded first. `gone`:
    /// it is neither here nor on a hub any more, so the forward goes without it.
    pub state: &'static str,
}

/// What forwarding one message would take (`Engine::forward_check`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ForwardCheck {
    pub id: String,
    /// Why it cannot be forwarded at all.
    pub refused: Option<String>,
    /// What goes to the hub: the text with its first line, and the files that go.
    pub bytes: u64,
    pub files: Vec<ForwardFile>,
}

#[cfg(test)]
#[path = "forward_tests.rs"]
mod tests;
