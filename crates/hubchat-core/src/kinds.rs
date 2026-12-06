//! Client kind classification (Mail hub 2.8.0 `client_kinds`, 2.9.0 `client_kind_system`):
//! maps canonical and legacy kind strings into the five UI/shell buckets
//! (`"person"`, `"org"`, `"agent"`, `"system"`, `"custom"`), matching `src/lib/kinds.ts`.

/// Classify a raw client kind string into `"person"`, `"org"`, `"agent"`, `"system"`, or `"custom"`.
pub fn base_kind(raw: &str) -> &'static str {
    let s = raw.trim();
    if s.is_empty() {
        return "person";
    }
    let lower = s.to_ascii_lowercase();
    if lower == "person" || lower.starts_with("person/") {
        return "person";
    }
    if lower == "agent/org"
        || lower.starts_with("agent/org/")
        || lower == "org"
        || lower.starts_with("org/")
    {
        return "org";
    }
    if lower == "agent"
        || lower.starts_with("agent/")
        || lower == "chat"
        || lower.starts_with("chat/")
    {
        return "agent";
    }
    if lower == "system" || lower.starts_with("system/") {
        return "system";
    }
    "custom"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_canonical_legacy_subtypes_and_custom() {
        assert_eq!(base_kind(""), "person");
        assert_eq!(base_kind("person"), "person");
        assert_eq!(base_kind("Person/Family"), "person");
        assert_eq!(base_kind("agent/org"), "org");
        assert_eq!(base_kind("Agent/Org/Ops"), "org");
        assert_eq!(base_kind("org"), "org");
        assert_eq!(base_kind("org/ops"), "org");
        assert_eq!(base_kind("agent"), "agent");
        assert_eq!(base_kind("agent/bot"), "agent");
        assert_eq!(base_kind("chat"), "agent");
        assert_eq!(base_kind("chat/session"), "agent");
        assert_eq!(base_kind("system"), "system");
        assert_eq!(base_kind("SYSTEM"), "system");
        assert_eq!(base_kind("system/Weather"), "system");
        assert_eq!(base_kind("SYSTEM/ci/deploy"), "system");
        assert_eq!(base_kind("Bridge/Slack"), "custom");
        assert_eq!(base_kind("webhook"), "custom");
    }
}
