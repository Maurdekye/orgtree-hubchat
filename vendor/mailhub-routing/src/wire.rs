//! Shared bytes for negotiated direct copies. The caller must check owner,
//! thread incarnation and upload provenance separately from the digest.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fmt;

const MAX_SAFE: i64 = (1 << 53) - 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Json,
    Text,
    Number,
    Depth,
    Envelope,
}

/// Apply to the original JSON bytes before ordinary Value decoding can
/// discard colliding names. Only use on opt-in v1 requests. Never include
/// untrusted values or whole request bodies in diagnostics.
pub fn parse_unique(raw: &[u8]) -> Result<Value, Invalid> {
    serde_json::from_slice::<Unique>(raw)
        .map(|x| x.0)
        .map_err(|_| Invalid::Json)
}

struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniqueVisitor).map(Unique)
    }
}

struct UniqueVisitor;
impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without repeated object keys")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(Unique(v)) = seq.next_element()? {
            items.push(v);
        }
        Ok(Value::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some(k) = map.next_key::<String>()? {
            if members.contains_key(&k) {
                return Err(de::Error::custom("repeated key"));
            }
            members.insert(k, map.next_value::<Unique>()?.0);
        }
        Ok(Value::Object(members))
    }
}

/// Canonical bytes follow the v1 UTF-8 key ordering even in applications
/// that enable serde_json's preserve_order feature.
pub fn canonical(value: &Value) -> Result<Vec<u8>, Invalid> {
    let mut out = Vec::new();
    write(value, &mut out, 0)?;
    Ok(out)
}

fn string(s: &str, out: &mut Vec<u8>) -> Result<(), Invalid> {
    if s.contains('\0') {
        return Err(Invalid::Text);
    }
    serde_json::to_writer(out, s).map_err(|_| Invalid::Json)
}

fn write(v: &Value, out: &mut Vec<u8>, depth: usize) -> Result<(), Invalid> {
    if depth >= 128 {
        return Err(Invalid::Depth);
    }
    match v {
        Value::String(s) => string(s, out)?,
        Value::Object(m) => {
            let mut entries: Vec<_> = m.iter().collect();
            entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
            out.push(b'{');
            for (i, (k, x)) in entries.into_iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                string(k, out)?;
                out.push(b':');
                write(x, out, depth + 1)?;
            }
            out.push(b'}');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, x) in items.iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                write(x, out, depth + 1)?;
            }
            out.push(b']');
        }
        Value::Number(n) => {
            let i = n
                .as_i64()
                .filter(|n| (-MAX_SAFE..=MAX_SAFE).contains(n))
                .ok_or(Invalid::Number)?;
            out.extend_from_slice(i.to_string().as_bytes());
        }
        Value::Bool(_) | Value::Null => serde_json::to_writer(out, v).map_err(|_| Invalid::Json)?,
    }
    Ok(())
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A literal path segment for v1 facts. Apply before minting a copy or
/// reconciling an ID from history. Do not apply this rule to v2 mail.
pub fn valid_route_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && !matches!(id, "." | "..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// The name to upload a file under and to put in its [`FileDigest`]: one that every hub
/// stores unchanged. Hubs on Windows and on Linux cut a path or drive off differently, and
/// copies whose names differ are refused.
pub fn file_name(name: &str) -> String {
    let clean = name.replace('\0', "");
    let mut s = clean.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    // "c:notes.txt" is notes.txt on drive c to a hub on Windows
    while let Some(i) = s.char_indices().nth(1).filter(|(_, c)| *c == ':').map(|(i, _)| i) {
        s = s[i + 1..].trim_start();
    }
    let cut = s.char_indices().nth(255).map_or(s.len(), |(i, _)| i);
    match s[..cut].trim_end() {
        "" => "file".into(),
        s => s.into(),
    }
}

/// A file as every hub has it: `name` from [`file_name`], the size and hash of its full bytes.
pub struct FileDigest<'a> {
    pub name: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
}

/// Use the full uploaded bytes, normalized stored filenames and original
/// sender timestamp. A named thread has no opaque main thread_id.
pub struct Content<'a> {
    pub from_owner: &'a str,
    pub to_owner: &'a str,
    pub conversation: &'a str,
    pub id: &'a str,
    pub kind: Option<&'a str>,
    pub sent_at: &'a str,
    pub thread_id: Option<&'a str>,
    pub reply_to: Option<&'a str>,
    pub meta: &'a Value,
    pub body_sha256: &'a str,
    pub files: &'a [FileDigest<'a>],
}

impl Content<'_> {
    pub fn digest(&self) -> Result<String, Invalid> {
        let named = self
            .conversation
            .strip_prefix("thread:")
            .is_some_and(|s| !s.is_empty());
        if (self.conversation != "main" && (!named || self.thread_id.is_some()))
            || !valid_route_id(self.id)
            || self.sent_at.is_empty()
            || [self.from_owner, self.to_owner, self.body_sha256]
                .into_iter()
                .chain(self.files.iter().map(|f| f.sha256))
                .any(|h| {
                    h.len() != 64
                        || !h
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
        {
            return Err(Invalid::Envelope);
        }
        let files: Vec<_> = self
            .files
            .iter()
            .map(|f| json!([f.name, f.bytes, f.sha256]))
            .collect();
        let input = json!([
            "mailhub/content/v1",
            self.from_owner,
            self.to_owner,
            self.conversation,
            self.id,
            self.kind,
            self.sent_at,
            self.thread_id,
            self.reply_to,
            self.meta,
            self.body_sha256,
            files
        ]);
        Ok(sha256(&canonical(&input)?))
    }
}
