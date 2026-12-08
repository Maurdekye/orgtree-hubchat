//! Message reactions on the wire (Mail hub 2.9.0, feature `reactions`).
//!
//! Pure-Rust Unicode emoji canonicalizer/validator (UTS #51, zero external
//! crates) matching Mail hub `hub/src/reactions.rs` and Orgtree engine 1:1,
//! plus wire types for `POST /api/reactions`, `POST /api/sync`, and
//! `GET /api/history?reactions=1`.

use serde::{Deserialize, Serialize};

/// Hub `/healthz` feature flag name.
pub const FEATURE: &str = "reactions";
/// Max distinct emojis one message may hold (matches Mail hub 2.9.0).
pub const MAX_PER_MESSAGE: usize = 20;
/// Max emojis one actor may place on a single message (matches Mail hub 2.9.0).
pub const MAX_PER_ACTOR: usize = 10;
/// Max UTF-8 bytes and Unicode scalar values allowed in one emoji reaction.
pub const MAX_EMOJI_BYTES: usize = 64;
pub const MAX_EMOJI_SCALARS: usize = 32;

/// One active reaction on a message (wire + store + UI projection).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reaction {
    pub by: String,
    pub emoji: String,
    pub at: String,
}

/// One changed message snapshot inside `SyncResult.reactions.changes`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ReactionChange {
    pub message_id: String,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
}

/// A sync answer's `reactions` object: what changed since our reaction cursor.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct ReactionNews {
    pub cursor: String,
    #[serde(default, deserialize_with = "known_changes")]
    pub changes: Vec<ReactionChange>,
    #[serde(default)]
    pub more: bool,
    /// Our cursor was ahead of or unknown to this hub: full replay from 0.
    #[serde(default)]
    pub reset: bool,
}

fn known_changes<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<ReactionChange>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// Response from `POST /api/reactions`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ReactionPostResult {
    #[serde(default)]
    pub ok: bool,
    pub message_id: String,
    #[serde(default)]
    pub changed: bool,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
}

/// One queued reaction mutation awaiting delivery to one hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReaction {
    pub hub: String,
    pub message_id: String,
    pub emoji: String,
    pub op: String,
    pub tries: i64,
    pub last_err: Option<String>,
    pub next_at: i64,
}

/// Locally queued reaction waiting to send on a message, serialized on `Message`
/// so the UI exposes a visible waiting state (e.g. while a contact's pinned hub
/// is offline or does not hold this message).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingReactionView {
    pub emoji: String,
    pub op: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_on_pinned_hub: bool,
}

// ------------------------------------------------ Unicode emoji validation

const VS15: char = '\u{FE0E}';
const VS16: char = '\u{FE0F}';
const ZWJ: char = '\u{200D}';
const KEYCAP: char = '\u{20E3}';
const BLACK_FLAG: char = '\u{1F3F4}';
const CANCEL_TAG: char = '\u{E007F}';

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

fn is_skin_tone(c: char) -> bool {
    matches!(c as u32, 0x1F3FB..=0x1F3FF)
}

fn is_keycap_base(c: char) -> bool {
    matches!(c, '0'..='9' | '#' | '*')
}

fn is_tag_spec(c: char) -> bool {
    matches!(c as u32, 0xE0020..=0xE007E)
}

/// Unicode 16.0 UTS #51 `Emoji_Presentation=Yes` (default emoji presentation;
/// canonical form omits `U+FE0F`).
fn is_emoji_presentation(c: char) -> bool {
    matches!(
        c as u32,
        0x231A..=0x231B
        | 0x23E9..=0x23EC
        | 0x23F0
        | 0x23F3
        | 0x25FD..=0x25FE
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267F
        | 0x2693
        | 0x26A1
        | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5
        | 0x26CE
        | 0x26D4
        | 0x26EA
        | 0x26F2..=0x26F3
        | 0x26F5
        | 0x26FA
        | 0x26FD
        | 0x2705
        | 0x270A..=0x270B
        | 0x2728
        | 0x274C
        | 0x274E
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0x1F004
        | 0x1F0CF
        | 0x1F18E
        | 0x1F191..=0x1F19A
        | 0x1F201
        | 0x1F21A
        | 0x1F22F
        | 0x1F232..=0x1F236
        | 0x1F238..=0x1F23A
        | 0x1F250..=0x1F251
        | 0x1F300..=0x1F320
        | 0x1F32D..=0x1F335
        | 0x1F337..=0x1F37C
        | 0x1F37E..=0x1F393
        | 0x1F3A0..=0x1F3CA
        | 0x1F3CF..=0x1F3D3
        | 0x1F3E0..=0x1F3F0
        | 0x1F3F4
        | 0x1F3F8..=0x1F3FA
        | 0x1F400..=0x1F43E
        | 0x1F440
        | 0x1F442..=0x1F4FC
        | 0x1F4FF..=0x1F53D
        | 0x1F54B..=0x1F54E
        | 0x1F550..=0x1F567
        | 0x1F57A
        | 0x1F595..=0x1F596
        | 0x1F5A4
        | 0x1F5FB..=0x1F64F
        | 0x1F680..=0x1F6C5
        | 0x1F6CC
        | 0x1F6D0..=0x1F6D2
        | 0x1F6D5..=0x1F6D7
        | 0x1F6DC..=0x1F6DF
        | 0x1F6EB..=0x1F6EC
        | 0x1F6F4..=0x1F6FC
        | 0x1F7E0..=0x1F7EB
        | 0x1F7F0
        | 0x1F90C..=0x1F93A
        | 0x1F93C..=0x1F945
        | 0x1F947..=0x1F9FF
        | 0x1FA70..=0x1FA7C
        | 0x1FA80..=0x1FA89
        | 0x1FA8F..=0x1FAC6
        | 0x1FACE..=0x1FADC
        | 0x1FADF..=0x1FAE9
        | 0x1FAF0..=0x1FAF8
    )
}

/// Unicode 16.0 UTS #51 `Emoji=Yes` with `Emoji_Presentation=No` (text-default
/// emoji; excludes ASCII keycap bases `[0-9#*]` and Regional Indicators).
fn is_text_default_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x00A9
        | 0x00AE
        | 0x203C
        | 0x2049
        | 0x2122
        | 0x2139
        | 0x2194..=0x2199
        | 0x21A9..=0x21AA
        | 0x2328
        | 0x23CF
        | 0x23ED..=0x23EF
        | 0x23F1..=0x23F2
        | 0x23F8..=0x23FA
        | 0x24C2
        | 0x25AA..=0x25AB
        | 0x25B6
        | 0x25C0
        | 0x25FB..=0x25FC
        | 0x2600..=0x2604
        | 0x260E
        | 0x2611
        | 0x2618
        | 0x261D
        | 0x2620
        | 0x2622..=0x2623
        | 0x2626
        | 0x262A
        | 0x262E..=0x262F
        | 0x2638..=0x263A
        | 0x2640
        | 0x2642
        | 0x265F
        | 0x2660
        | 0x2663
        | 0x2665..=0x2666
        | 0x2668
        | 0x267B
        | 0x267E
        | 0x2692
        | 0x2694..=0x2697
        | 0x2699
        | 0x269B..=0x269C
        | 0x26A0
        | 0x26A7
        | 0x26B0..=0x26B1
        | 0x26C8
        | 0x26CF
        | 0x26D1
        | 0x26D3
        | 0x26E9
        | 0x26F0..=0x26F1
        | 0x26F4
        | 0x26F7..=0x26F9
        | 0x2702
        | 0x2708..=0x2709
        | 0x270C..=0x270D
        | 0x270F
        | 0x2712
        | 0x2714
        | 0x2716
        | 0x271D
        | 0x2721
        | 0x2733..=0x2734
        | 0x2744
        | 0x2747
        | 0x2763..=0x2764
        | 0x27A1
        | 0x2934..=0x2935
        | 0x2B05..=0x2B07
        | 0x3030
        | 0x303D
        | 0x3297
        | 0x3299
        | 0x1F170..=0x1F171
        | 0x1F17E..=0x1F17F
        | 0x1F202
        | 0x1F237
        | 0x1F321
        | 0x1F324..=0x1F32C
        | 0x1F336
        | 0x1F37D
        | 0x1F396..=0x1F397
        | 0x1F399..=0x1F39B
        | 0x1F39E..=0x1F39F
        | 0x1F3CB..=0x1F3CE
        | 0x1F3D4..=0x1F3DF
        | 0x1F3F3
        | 0x1F3F5
        | 0x1F3F7
        | 0x1F43F
        | 0x1F441
        | 0x1F4FD
        | 0x1F549..=0x1F54A
        | 0x1F56F..=0x1F570
        | 0x1F573..=0x1F579
        | 0x1F587
        | 0x1F58A..=0x1F58D
        | 0x1F590
        | 0x1F5A5
        | 0x1F5A8
        | 0x1F5B1..=0x1F5B2
        | 0x1F5BC
        | 0x1F5C2..=0x1F5C4
        | 0x1F5D1..=0x1F5D3
        | 0x1F5DC..=0x1F5DE
        | 0x1F5E1
        | 0x1F5E3
        | 0x1F5E8
        | 0x1F5EF
        | 0x1F5F3
        | 0x1F5FA
        | 0x1F6CB
        | 0x1F6CD..=0x1F6CF
        | 0x1F6E0..=0x1F6E5
        | 0x1F6E9
        | 0x1F6F0
        | 0x1F6F3
    )
}

fn is_emoji_base(c: char) -> bool {
    is_emoji_presentation(c) || is_text_default_emoji(c)
}

fn is_forbidden(c: char) -> bool {
    let u = c as u32;
    c.is_whitespace()
        || u <= 0x1F
        || (0x7F..=0x9F).contains(&u)
        || matches!(
            u,
            0x061C
                | 0x200C
                | 0x200E
                | 0x200F
                | 0x202A..=0x202E
                | 0x2066..=0x2069
                | 0xFEFF
        )
        || (0xFDD0..=0xFDEF).contains(&u)
        || (u & 0xFFFE) == 0xFFFE
}

/// Validate and canonicalize one single Unicode emoji grapheme cluster.
/// Mirrors Mail hub `hub/src/reactions.rs::canonical_emoji` 1:1.
pub fn canonical_emoji(raw: &str) -> std::result::Result<String, &'static str> {
    const ERR: &str = "emoji must be a single valid Unicode emoji";
    if raw.is_empty() || raw.len() > MAX_EMOJI_BYTES {
        return Err(ERR);
    }
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() > MAX_EMOJI_SCALARS || chars.iter().any(|&c| is_forbidden(c)) {
        return Err(ERR);
    }

    // 1. Keycap sequence: [0-9#*] [FE0F|FE0E]? U+20E3 -> <base> + FE0F + 20E3
    match chars.as_slice() {
        [base, KEYCAP] if is_keycap_base(*base) => {
            return Ok(format!("{base}{VS16}{KEYCAP}"));
        }
        [base, VS16 | VS15, KEYCAP] if is_keycap_base(*base) => {
            return Ok(format!("{base}{VS16}{KEYCAP}"));
        }
        _ => {}
    }

    // 2. Flag sequence: exactly 2 Regional Indicators
    if chars.len() == 2 && is_regional_indicator(chars[0]) && is_regional_indicator(chars[1]) {
        return Ok(raw.to_string());
    }

    // 3. Tag sequence (subdivision flags): U+1F3F4 + 1..=30 tag_spec + U+E007F
    if chars.len() >= 3 && chars[0] == BLACK_FLAG && *chars.last().unwrap() == CANCEL_TAG {
        if chars[1..chars.len() - 1].iter().all(|&c| is_tag_spec(c)) {
            return Ok(raw.to_string());
        }
        return Err(ERR);
    }

    // 4. ZWJ sequence (or single emoji element): elem (U+200D elem)*
    if chars[0] == ZWJ || *chars.last().unwrap() == ZWJ {
        return Err(ERR);
    }
    let mut out = String::with_capacity(raw.len() + 4);
    for (idx, part) in chars.split(|&c| c == ZWJ).enumerate() {
        if part.is_empty() {
            return Err(ERR);
        }
        let (base, tone) = match part {
            [b] if is_emoji_base(*b) => (*b, None),
            [b, VS16 | VS15] if is_emoji_base(*b) => (*b, None),
            [b, t] if is_emoji_base(*b) && is_skin_tone(*t) => (*b, Some(*t)),
            [b, VS16 | VS15, t] if is_emoji_base(*b) && is_skin_tone(*t) => (*b, Some(*t)),
            _ => return Err(ERR),
        };
        if idx > 0 {
            out.push(ZWJ);
        }
        out.push(base);
        if let Some(t) = tone {
            out.push(t);
        } else if is_text_default_emoji(base) {
            out.push(VS16);
        }
    }
    if out.len() > MAX_EMOJI_BYTES || out.chars().count() > MAX_EMOJI_SCALARS {
        return Err(ERR);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_emoji_matches_shared_vectors() {
        assert_eq!(canonical_emoji("👍").unwrap(), "👍");
        assert_eq!(canonical_emoji("👍\u{FE0F}").unwrap(), "👍");
        assert_eq!(canonical_emoji("❤").unwrap(), "❤️");
        assert_eq!(canonical_emoji("❤\u{FE0E}").unwrap(), "❤️");
        assert_eq!(canonical_emoji("❤️").unwrap(), "❤️");
        assert_eq!(canonical_emoji("☑").unwrap(), "☑️");
        assert_eq!(canonical_emoji("☀").unwrap(), "☀️");
        assert_eq!(canonical_emoji("1\u{20E3}").unwrap(), "1\u{FE0F}\u{20E3}");
        assert_eq!(canonical_emoji("#\u{FE0E}\u{20E3}").unwrap(), "#\u{FE0F}\u{20E3}");
        assert_eq!(canonical_emoji("👍🏽").unwrap(), "👍🏽");
        assert_eq!(canonical_emoji("☝\u{FE0F}🏽").unwrap(), "☝🏽");
        assert_eq!(canonical_emoji("🇮🇱").unwrap(), "🇮🇱");
        assert_eq!(canonical_emoji("👨‍👩‍👧‍👦").unwrap(), "👨‍👩‍👧‍👦");
        assert_eq!(canonical_emoji("🏴󠁧󠁢󠁳󠁣󠁴󠁿").unwrap(), "🏴󠁧󠁢󠁳󠁣󠁴󠁿");
        assert_eq!(canonical_emoji("✅").unwrap(), "✅");
        assert_eq!(canonical_emoji("👀").unwrap(), "👀");

        for bad in [
            "",
            " ",
            "a",
            "1",
            "ok",
            "👍 ",
            " 👍",
            "👍😂",
            "👀👀",
            "👍\n",
            "\u{202E}👍",
            "\u{200D}👍",
            "👍\u{200D}",
            "🇮",
            "🇮🇱🇺🇸",
            "🏽",
        ] {
            assert!(canonical_emoji(bad).is_err(), "expected reject for {bad:?}");
        }
    }

    #[test]
    fn bundled_emoji_table_entries_all_pass_validator() {
        let data_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../src/lib/emojiData.ts");
        let src = std::fs::read_to_string(&data_path).unwrap_or_else(|e| {
            panic!("missing bundled emoji data at {}: {e}", data_path.display())
        });
        let marker = "export const EMOJI_PACKED = `";
        let start = src
            .find(marker)
            .expect("EMOJI_PACKED marker missing in src/lib/emojiData.ts")
            + marker.len();
        let rest = &src[start..];
        let end = rest
            .find("`;")
            .expect("closing backtick for EMOJI_PACKED missing");
        let packed = &rest[..end];

        let tones = ["\u{1F3FB}", "\u{1F3FC}", "\u{1F3FD}", "\u{1F3FE}", "\u{1F3FF}"];
        let mut base_count = 0usize;
        let mut tone_base_count = 0usize;
        let mut total_checked = 0usize;

        for (lineno, line) in packed.lines().enumerate() {
            if line.is_empty() {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            assert!(
                cols.len() >= 3,
                "malformed emojiData row {}: {line:?}",
                lineno + 1
            );
            let emoji = cols[1];
            let tone = cols.get(4).copied().unwrap_or("");
            let canon = canonical_emoji(emoji).unwrap_or_else(|e| {
                panic!("base row {} ({emoji:?}) rejected by canonical_emoji: {e}", lineno + 1)
            });
            assert_eq!(
                canon, emoji,
                "base row {} ({emoji:?}) is not already canonical (got {canon:?})",
                lineno + 1
            );
            base_count += 1;
            total_checked += 1;

            if !tone.is_empty() {
                tone_base_count += 1;
                for m in tones {
                    let toned = if tone == "1" {
                        let mut chars = emoji.chars();
                        let first = chars.next().expect("non-empty emoji");
                        let rest_str = chars.as_str();
                        let tail = rest_str.strip_prefix('\u{FE0F}').unwrap_or(rest_str);
                        format!("{first}{m}{tail}")
                    } else {
                        tone.replace('T', m)
                    };
                    let toned_canon = canonical_emoji(&toned).unwrap_or_else(|e| {
                        panic!(
                            "toned row {} ({toned:?}) rejected by canonical_emoji: {e}",
                            lineno + 1
                        )
                    });
                    assert_eq!(
                        toned_canon, toned,
                        "toned row {} ({toned:?}) is not canonical (got {toned_canon:?})",
                        lineno + 1
                    );
                    total_checked += 1;
                }
            }
        }

        assert!(base_count >= 1800, "expected full Unicode catalog (>=1800), got {base_count}");
        assert!(tone_base_count >= 300, "expected tone-capable entries (>=300), got {tone_base_count}");
        assert_eq!(total_checked, base_count + tone_base_count * 5);
    }
}
