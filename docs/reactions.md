# Message Reactions (Hubchat 1.7.0, Mail Hub 2.9.0 `reactions`)

First-class mutable emoji reactions across Desktop, Android, and Hubchat Web / iPhone. Design spec: Revision 2 of the reactions plan (`USER` rulings 2026-12-06 15:11Z, 15:13Z, 15:17Z).

## Core & Storage (`crates/hubchat-core`)

- **Schema (migration 30):**
  - `message_reactions(message_id, actor_slug, emoji, at)` — canonical union shown by the UI, loaded in batched 500-row chunks inside `Store::messages_where` (flat in history; never increments `attach_queries`), `ON DELETE CASCADE` from `messages`.
  - `message_reaction_hubs(hub, message_id, actor_slug, emoji, at)` — per-hub snapshots for lossless multi-hub union (`MIN(at)` per `(actor_slug, emoji)`). Hub B reporting `[]` never wipes a reaction present on Hub A; Hub B repeating Hub A's reaction produces an empty delta (zero double notifications). Removing/forgetting a hub cleans its rows and recomputes surviving messages.
  - `pending_reactions(hub, message_id, emoji, op, tries, last_err, next_at)` — coalesced offline outbound queue (`PRIMARY KEY (hub, message_id, emoji)` collapses rapid offline toggles into the final `add`/`remove` op). Optimistic updates appear immediately; terminal `403`/`404`/`422` refusals drop the matching pending row (only if `op` did not flip meanwhile), revert optimistic UI, and emit `Event::ReactionFailed` (toast). `429`/`5xx` schedule backoff retries.
- **Emoji validation (`reactions.rs`):** Pure-Rust UTS #51 `canonical_emoji` (zero external crates, WASM-safe) mirrored 1:1 with Mail hub `hub/src/reactions.rs` (≤ 32 scalars, ≤ 64 UTF-8 bytes, single emoji grapheme cluster, canonical `U+FE0F`, 10/actor and 20 distinct/message limits).
- **Wire (`hub_v2.rs`, `hub_threads.rs`, `engine_reactions.rs`):**
  - Opt-in `"reactions": "<cursor>"` on `POST /api/sync` (and `/api/stream`), persisted in `sync.reactions_cursor.<url>` and cleaned in `forget_hub_sync`.
  - `GET /api/history?reactions=1` on scroll-back, fill-in, and re-fetch (`history_in_with_reactions`) for hubs advertising `"reactions"`.
  - Persists `hub.reactions.<url>` on `/healthz` and exposes it on `HubStatus.supports_reactions_cached` so offline reactions still queue cleanly when connecting/disconnected (never on disabled hubs). When a connected hub upgrades in place or a stream reconnects with changed `/healthz` capabilities or version (including `typing_only` answers and Hubchat Web long-poll), `sync_session` / `mail_session` return `SessionEnd::Reprobe` so `hub_loop` immediately re-runs `session()` without a `Disconnected` flicker, refreshing `features`, `version`, `hub.reactions.<url>`, `hub.client_kinds.<url>`, emitting `Event::Hub`, and recomputing session feature flags (`reactions_wanted`, `cancel_send`, etc.).
  - Routes `POST /api/reactions` only to enabled hubs in `message_hubs` that support `"reactions"` (strictly narrowed to the contact's pinned hub when pinned); `Message.hubs` exposes `message_hubs` in batched 500-row chunks inside `load_for_messages` (flat in history; never touches `attach_queries`).

## Opt-In Notifications & Push (`core.rs`, `tray.rs`, `shell.rs`, `engine_webpush.rs`)

- **Default OFF:** `settings.notify_reactions` defaults to `false` (`NotifySettings.reactions`). Zero first-reaction inference in Hubchat.
- **When OFF:** Zero local notifications, zero sounds, zero unread bumps, zero pushes (`POST /api/push` sends `"reactions": false`).
- **When ON:** **Settings › Notifications › Reactions** (disabled while master Notifications is off; mirrored in desktop tray submenu) notifies on **every added non-self reaction** during live sync:
  - Removals, self-reactions, initial catch-up (`cursor == ""` / `start: "now"`), hub `reset: true`, history backfill, and toggling the setting `false → true` never notify.
  - Never bumps chat unread count or reorders chats; `notification_reply::reaction_notice` always sets `can_reply() == false` (no Android inline reply; tapping opens the chat/thread). Suppressed by `dnd`, `quiet` (other active device), or open foreground chat. Respects `preview` (`Reacted 👍 to “<gist>”` vs `New reaction`).
  - Propagates `"reactions": true|false` on `POST /api/push` for both **Web Push** (`WebPush.reactions` included in `WebPush::mark()`, waking `status_wake`) and **Android UnifiedPush** (`Engine::register_push` + `platform.refresh_push()` on toggle).

## UI & UX Symmetry (`src/`)

- **Quick strip:** 7 curated emojis `👍 ❤️ 😂 😮 😢 👀 ✅` (`src/lib/reactions.ts::QUICK_EMOJIS`); any valid single Unicode emoji received on the wire renders faithfully.
- **Desktop:** `[React]` (`add_reaction`) first in `.msg-actions` hover bar opening viewport- and titlebar-clamped `.pop.react-picker` (closes on outside click / `Escape` / scroll / resize / blur — never `onMouseLeave`); `.ctx-reacts` top emoji strip inside `CtxMenu` right-click menu; long-press on wide touch screens opens bubble menu.
- **Android & narrow Web:** `.react-strip` directly beneath `.appbar.select` when 1 message is selected (`44×44 px` touch targets, safe-area aware); long-press on a reaction pill opens `<ReactionSheet>` attribution sheet.
- **Pills & Info:** `.reacts` below `.row` and above `.failed-line`, left-aligned on `.msg.in` and right-aligned on `.msg.out`; count hidden at `1`, shown at `≥ 2`; `.mine` highlight; earliest-first deterministic sort (`at ASC, emoji ASC`); hover tooltip + **"Reactions"** section in `MessageInfo`.
- **Disabled states:** Hidden on unsent/local/failed messages, blocked/lockdown-closed chats, and removed/leftover threads; disabled with hub-named tooltip aligned with `Engine::react` (`Message.hubs` — always serialized from `message_hubs` including `[]` when a retained message has no live hub copies — contact `pinnedHub`, `HubStatus.supports_reactions_cached`): `"This message isn't on <hub>."` (pinned hub lacks message), `"This message isn't on any hub."` (retained message whose hub was removed), `"<hub> is disabled."`, `"Connecting to <hub>…"` / `"<hub> is offline."` (when connecting/offline without cached flag; otherwise offline queueing is enabled), `"<hub> needs an update for reactions."` (connected `< 2.9.0` without `"reactions"`), or `"Update Hubchat to react on <hub>."` (connected `>= 2.9.0` without `"reactions"`). Adding or removing a hub copy for an existing message emits `Event::ChatFilled` so loaded history beyond the 200-row routine window refreshes `Message.hubs` while ordinary receipt updates remain windowed.
