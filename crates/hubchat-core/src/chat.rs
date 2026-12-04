//! What a chat is called (threads, Mail hub 2.7.0; docs/threads.md).
//!
//! A chat is the main conversation with a contact or one of its threads. Its
//! KEY is the contact's address for the main conversation, exactly as before
//! threads, and `<address>/<thread>` for a thread. An address never holds a
//! `/` (lowercase letters, digits, `.`, `_`, `-`), so a key splits one way.
//!
//! Everything that is per conversation takes the key where it took the
//! contact's address before: messages (`messages.peer`), drafts, unread
//! counts, read marks, history pages, typing, the send queue, events to the
//! window. So inside a thread everything works as in a chat. What is about
//! the CONTACT (the directory, presence, blocks, pictures, Close DM, the
//! tray's and the launcher's recent contacts) takes `contact(key)`.

/// The longest thread name the hub takes.
pub const THREAD_NAME_MAX: usize = 64;

/// A thread's name as the hub takes it: 1 to 64 characters, lowercase
/// letters and digits in groups joined by single hyphens.
pub fn valid_thread(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= THREAD_NAME_MAX
        && name.split('-').all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// The key of the main conversation with `contact` (None), or of its
/// thread `thread`.
pub fn key(contact: &str, thread: Option<&str>) -> String {
    match thread {
        Some(t) if !t.is_empty() => format!("{contact}/{t}"),
        _ => contact.to_owned(),
    }
}

/// A key's contact and, for a thread, its name.
pub fn split(key: &str) -> (&str, Option<&str>) {
    match key.split_once('/') {
        Some((contact, thread)) => (contact, Some(thread)),
        None => (key, None),
    }
}

/// The contact a chat is with.
/// What a chat is called where one line names it (a notification, the
/// Jump List): the contact's name, and for a thread its name after it,
/// "Acme · release-notes".
pub fn titled(name: &str, thread: Option<&str>) -> String {
    match thread {
        Some(t) => format!("{name} \u{b7} {t}"),
        None => name.to_owned(),
    }
}

pub fn contact(key: &str) -> &str {
    split(key).0
}

/// The thread a chat is, None for a main conversation.
pub fn thread(key: &str) -> Option<&str> {
    split(key).1
}

/// What is said of a message whose thread was removed before it was sent.
/// A send whose thread went, and another took its name, between the user's Send and the queue.
pub const THREAD_CHANGED: &str = "This thread is not the one this was written in any more. It was not sent anywhere: copy what you still need into another conversation.";
/// A Close or Reopen picked on a row of a thread that went, when another has its name now.
pub const THREAD_REPLACED: &str = "This thread was removed, and another one has its name now. Nothing was changed.";
pub const THREAD_GONE: &str = "This thread was removed before the message was sent. It was not sent anywhere else: copy what you still need into another conversation.";

/// The name under which what was never sent of a removed thread is kept (its
/// unsent messages and its draft): `<thread>~<n>`. That is no thread name,
/// so nothing kept there can be sent, and a thread made later under the same
/// name starts empty.
pub fn gone(thread: &str, n: i64) -> String {
    format!("{thread}~{n}")
}

/// Whether a chat's thread part names what is left of a removed thread.
pub fn is_gone(thread: &str) -> bool {
    thread.contains('~')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_the_address_or_the_address_and_the_thread() {
        assert_eq!(key("alex.3f9c2a", None), "alex.3f9c2a");
        // what is left of a removed thread is no thread: nothing is sent there
        assert!(is_gone(&gone("plans", 1)) && !valid_thread(&gone("plans", 1)) && !is_gone("plans"));
        assert_eq!(split(&key("alex.3f9c2a", Some(&gone("plans", 2)))), ("alex.3f9c2a", Some("plans~2")));
        assert_eq!(key("alex.3f9c2a", Some("")), "alex.3f9c2a");
        assert_eq!(key("alex.3f9c2a", Some("release-notes")), "alex.3f9c2a/release-notes");
        assert_eq!(split("alex.3f9c2a"), ("alex.3f9c2a", None));
        assert_eq!(split("alex.3f9c2a/release-notes"), ("alex.3f9c2a", Some("release-notes")));
        assert_eq!(contact("a_b.c-d/x"), "a_b.c-d");
        assert_eq!(thread("a_b.c-d/x"), Some("x"));
        assert_eq!(thread("a_b.c-d"), None);
    }

    #[test]
    fn a_thread_name_is_hyphenated_lowercase_groups() {
        for ok in ["a", "release-notes", "q4-2026-plan", "0", &"a".repeat(64)] {
            assert!(valid_thread(ok), "{ok}");
        }
        for bad in ["", "-a", "a-", "a--b", "Release", "release notes", "a_b", "a/b", "é", &"a".repeat(65)] {
            assert!(!valid_thread(bad), "{bad}");
        }
    }
}
