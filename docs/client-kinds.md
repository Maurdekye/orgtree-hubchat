# Client kinds (Hubchat 1.6.1+, Mail hub 2.8.0+ / 2.9.0 `client_kind_system`)

Mail hub 2.8.0 (`client_kinds` in `/healthz` `features`) makes every hub capability symmetric across all client kinds, supports free-form kind strings and subtypes, renames the built-in non-person defaults to `agent` and `agent/org` (with legacy API aliases `chat` -> `agent` and `org` -> `agent/org`), retires per-thread `thread_status` (`listening`), and wraps per-thread `active` + `active_at` ("last seen") back into threads. Mail hub 2.9.0 (`client_kind_system`) adds a fourth recognized base kind, `system` / `system/<X>`, for fully automated deterministic command bots.

## Classification and UI

Shared by `crates/hubchat-core/src/kinds.rs` and `src/lib/kinds.ts` (`parseKind`):

| Kind / prefix | Bucket (`base`) | Card / chip label | Accent / CSS class | Avatar shape & fallback |
| --- | --- | --- | --- | --- |
| `person`, `person/<X>`, empty | `person` | `Person` / `<X>` | Neutral grey (`k-person`) | Circle (`50%`), initials |
| `agent`, `agent/<X>`, legacy `chat`, `chat/<X>` | `agent` | `Agent` / `<X>` | Sky blue (`k-chat`) | Rounded square (`28%`), `terminal` icon only when no picture is set |
| `agent/org`, `agent/org/<X>`, legacy `org`, `org/<X>` | `org` | `Orgtree org` / `<X>` | Terracotta (`k-org`) | Rounded square (`28%`), initials; inherits Orgtree deep links & "Open in Orgtree" |
| `system`, `system/<X>` | `system` | `System` / `<X>` | Teal (`k-system`, `#4fd1c5` dark / `#0f766e` light, sharper `4px` chip corner radius, borderless, Material `memory` microchip icon) | Borderless small-radius square (`10%`), initials (pictures clip to `10%`) |
| Any other custom kind string | `custom` | Raw string | Violet (`k-custom`, `#c09cf7` dark / `#6e44b5` light, dashed border on chips, Material `label` icon) | Rounded square (`28%`), violet initials |

*Pre-2.8.0 empty-kind note:* Mail hub 2.8.0+ always emits a non-empty kind string. On older hubs where a roster row omits `kind` or sends `""`, each app keeps its historical fallback: Hubchat defaults empty kinds to `person`, while Orgtree defaults empty kinds to `org`.

- **Profile pictures & shortcuts:** Every client kind may set and display profile pictures (`store_pictures.rs`, `engine_pictures.rs`, `Avatar`, `MentionMark`, `tray_recent.rs`, `trayrecent-view.ts`, `shortcutAvatars.ts`) and appear in Windows Jump List / Android dynamic launcher shortcuts (`store_shortcuts.rs`, `LauncherAvatarRecipe.kt`, `LauncherAvatar.kt`). Windows Jump List (`avatarFallback.ts`), tray recent (`traymenu.css`), and Android launcher shortcuts (`LauncherAvatar.kt`) mirror the `10%` small corner radius and teal palette for `system`.
- **List filters:**
  - Chat list: `All | Agents | People` + `Systems` when any `system` contact exists + `Other` when any custom-kind contact exists (`Agents` includes `agent*` and `agent/org*`).
  - Directory: `All | People | Orgs | Agents` + `Systems` when any `system` contact exists + `Other` when any custom-kind contact exists (`Orgs` = `agent/org*`, `Agents` = non-org `agent*`).
- **Mentions:** Composer accepts `@org:`, `@person:`, `@agent:`, `@system:`, and legacy `@chat:` filter prefixes (matching by `kindBase`). Reach tooltips show `"Online · <type>"` with the subtype or custom string when present.
- **Multi-hub directory merge (`store.rs`):** When a contact appears on both an older hub and a `client_kinds`-capable hub, the `client_kinds` hub's kind wins; when both support `client_kinds`, the newer `kind_at` timestamp wins.
- **Per-thread last seen (`store_threads.rs`, `engine.rs`, `peers.ts`):**
  - `Engine::set_active_thread` tracks the open foreground thread from `hc_ui_state` (Desktop, Android, and Web) and includes `{ with, thread }` on `POST /api/devices/active` to `client_kinds` hubs while active.
  - `SyncResult::thread_active` and `HubThread::active_at` merge across hubs into `Thread.{active, active_at, active_hub}` and drive per-thread `"active now"` / `"last seen <ago>"` in the conversation header and offline note (`threadLastSeen`), falling back to contact last seen when a thread has no per-thread data yet.
