# Secure hubs (Hubchat 1.8.0 / Mail hub 2.10.0)

Optional hub access tokens (`mht1_...`) and short-lived invites (`mhi1_...`) for Mail hubs with feature `secure_hubs`, off by default.

Decided: user 2026-12-13 `m05012268b5dd` via Orgtree docket `mail-hub-secure-hubs-optional-access-tokens-requ`.

## Secret storage & redaction

- Per-hub access tokens (`mht1_...`) normally live in each platform's encrypted secret store — never in SQLite `hubs`, URLs, logs, `Debug`, or link/QR/key-file bundles — with an owner-only unencrypted JSON file fallback on Linux when no Secret Service keyring is available (`src-tauri/src/secrets.rs`):
  - Windows: DPAPI `hub-tokens.dpapi` (`src-tauri/src/secrets.rs`).
  - macOS: Keychain (`service="dev.orgtree.hubchat"`, `account="hub-tokens:<data-dir>"`).
  - Linux: desktop Secret Service keyring (`service="dev.orgtree.hubchat"`, `account="hub-tokens:<data-dir>"`), or — only when no Secret Service is available in the session (`linux_key_storage() == "file"`) — an **unencrypted** JSON file at `identity-store/hub-tokens.json` protected by owner-only permissions (directory `0700`, file `0600`; `src-tauri/src/secrets.rs:130, 354–405`).
  - Android: `SecretBox` `hub-tokens.sealed`.
  - Hubchat Web: IndexedDB `hub_tokens` encrypted with a non-extractable AES-256-GCM `CryptoKey` (`src/web/keys.ts`).
- `HubClient::access_token` is held in a zeroizing `SecretToken` wrapper; `Debug` redacts tokens and invites across `SecretToken`, `RedeemedToken`, `SetupLink`, and `HubInviteLink`.
- `src-tauri/src/trace.rs` scrubs `mht1_*`, `mhi1_*`, `X-Hub-Token`, and `orgtree-hub-token.*` before writing logs.
- Hubchat Web server stays 100% stateless: never place tokens or invites in `/config.json` or `HUBCHAT_WEB_SUGGEST_HUBS` (see `docs/hubchat-web-server.md`).

## Transport, `HubState::TokenRequired`, and push recovery

- `HubClient` attaches `X-Hub-Token` to all hub HTTP routes and native WebSocket `/api/stream` upgrades, except `POST /api/tokens/redeem` (which sends neither `X-Hub-Token` nor `X-Org-Auth`).
- `Error::HubToken` returns `status() -> None` so generic HTTP 403/401 branches never misclassify token refusals as lockdown, bad identity, or permanent send failure.
- Native WebSocket `403` JSON `hub_token_*` and WS close `4403` surface `Error::HubToken` directly without downgrading to HTTP long polling (`crates/hubchat-core/src/stream.rs`).
- On `Error::HubToken`, `Engine` pauses the hub in `HubState::TokenRequired` (`retry_at_ms = None`, no retry hammer), holds queued outgoing sends and pending deletes (`Drain::Stop`), and allows Android periodic `check_now` to return `true` promptly when remaining queued messages belong only to blocked/disabled hubs.
- Saving or changing a hub token (`Engine::set_hub_token`) clears `webpush.said.<url>` (and refreshes Android push sync) so Web Push / UnifiedPush re-registers with the new token (P1), wakes the paused hub, and delivers held messages.
- While paused in `TokenRequired`, a periodic `/healthz` recheck (5 minutes; configurable in tests) auto-recovers if the hub disables `secure` mode.

## Discovery, deduplication, and linking

- Redacted secure `/healthz` (`door_redacted == true`, or `secure && door.is_none()`) yields `Door::Unknown` instead of `Door::Off` (`crates/hubchat-core/src/door.rs`).
- `merge_same_hubs_identified` deduplicates by stable `hub_id` first and keeps distinct hubs with `orgs: None` separate (`crates/hubchat-core/src/link.rs`).
- `hubchat://setup` supports `v=2` (`invite=mhi1_...`), redeems on confirm only (`Engine::setup_join_with_token`), persists the minted token only on success, and restores any prior working token on failure.
- `hubchat://hub?v=1&url=...&invite=...` (`HubInviteLink`) prefills hub URL and invite in onboarding/add-hub flows and redeems on confirm.
- Device linking (`hc_link_start`, `hc_link_probe_hub`) accepts an ephemeral in-memory token or invite before registration (P4), persists nothing until `hc_link_confirm`, and discards ephemeral tokens on cancel.
- One-step `.mailhub-invite` files (Hubchat 1.8.1 / Mail hub 2.10.1):
  - Canonical v1 JSON (`format: "orgtree-mailhub-invite"`, `version: 1`, `invite: "mhi1_..."`, optional `hubs`/`hub`, `hub_name`, `hub_id`, `label`, `expires_at`, max 16 KiB) plus legacy Mail hub 2.10.0 `invite create --json` fallback (treated as address-less). `Debug` redacts `invite` (`crates/hubchat-core/src/invite_file.rs`).
  - `HubClient::redeem_invite` disables HTTP redirects on native and refuses 3xx responses everywhere so bearer invites are never forwarded across redirects.
  - `Engine::accept_hub_invite_file` checks `hub_id` ONLY when present in the file (skipping when absent so an address-less file can be tried against any hub; a wrong hub refuses without spending it), enforces HTTPS-only on Hubchat Web (`allow_http = false`), deduplicates existing hubs, re-enables disabled hubs, clears `webpush.said.<url>`, wakes `TokenRequired` holds, and preserves existing saved tokens on error. In device linking (`onPick`), `probe_invite_file` probes without redeeming or persisting until link confirmation.
  - UI entry points: first setup screen **I have an invite file** (desktop, Android, and Hubchat Web) plus drag-and-drop or OS-open on the first screen before an account exists; and **Import invite file** / drag-and-drop in **Settings > Hubs**, onboarding **Add your hub**, and **HubTokenModal** (existing hub).
  - First-screen invite setup (`Onboarding.tsx`, `InviteFileModal.tsx`, `lib/inviteFile.ts`, `lib/localNetwork.ts`): validates the file locally without contacting any hub (damaged, expired, or Hubchat Web HTTP-only files stay on the first screen with all choices intact); previews hub name, address(es), label, expiry, and the `"The hub can read your messages."` privacy note (asking for the hub address first on address-less files); explains on `"Who are you?"` that this creates a new identity and offers `"Already use Hubchat on another device? Bring your existing identity instead."` (holding the invite until that identity arrives); creates the identity and joins the hub through the shared Android 17 Local Network Protection check (`acceptInviteWithLocalNetwork`, VPN exemption included, `LocalNetworkCard` + resume auto-retry, shared with `InviteFileModal`); omits `"This is you"` and lands on `"You've joined <hub name>"` with the new `@net:…` address and **Copy address** visible, joined hub checked, and **Continue** enabled to `"Save your recovery words"`. If joining fails or needs local network permission after account creation, the account stays, the heading stays `"Add your hub"`, and the invite is kept with **Try again** (or `LocalNetworkCard`) beside the secret-scrubbed reason and `<HubAdder>` ready. Opening/dropping an invite mid-setup preserves typed inputs (offering a hub-bearing invite in place on `"Who are you?"`, or holding it for `"Add your hub"` with a notice, including while account creation is in flight); an invite opened while **Scan setup code** (`SetupFlow`) covers the screen is held with a notice and offered once setup finishes (in the app) or cancels (on onboarding), and opening an invite closes a covering setup guide (`Guide.tsx`). Joining via `InviteFileModal` on `"This is you"` also reflects in `"Add your hub"` so **Continue** stays enabled, and Hubchat Web prevents unhandled file drops from navigating away from the page.
  - Double-click / OS Open With / Android Share: Windows (`src-tauri/windows/installer-hooks.nsh` `OpenWithProgids` only, never overwriting `.mailhub-invite` `(Default)`), macOS (`src-tauri/Info.plist` `LSHandlerRank: Alternate`), Linux (`src-tauri/src/linux_scheme.rs` `dev.orgtree.hubchat.invite.desktop` + shared-mime-info XML without editing `mimeapps.list` defaults), and Android (`ACTION_VIEW` + `ACTION_SEND` in `AndroidManifest.xml`, reading <= 16 KiB immediately in `ConnectionService.captureInviteIntent` before temporary URI grants expire). Opening with an existing identity shows `InviteFileModal` (address-less files prompt for the hub address first, then confirm hub/label/expiry + **Join**; nothing is redeemed before **Join**); opening before an identity exists enters the first-screen invite setup flow directly (except during lost-key / store-mismatch recovery, where it stays held).

### The card in a chat

A file named `*.mailhub-invite` (any letter case, at most 16 KiB) shows in a chat, thread or feed as the hub's card (`src/components/InviteCard.tsx`, `src/lib/inviteCard.ts`), received or sent (user 2026-12-28).

- **Reading:** through the picture preview commands (`hc_attachment_preview`, `hc_feed_file_preview`; `shown_max` in `src-tauri/src/media.rs` and `crates/hubchat-web/src/files.rs`), so from this device or the hub that holds the message, never into Downloads. Showing the card never contacts a hub named in the file.
- **Shown:** the hub's name (your own for a hub you have), its addresses and whether each is `https`, the expiry, your state with the hub, and the last try's error. Never the invite code.
- **A hub you have** is found by address only (`hubOfInvite`): the `hub_id` in a file is a claim of whoever wrote it. A file without an address shows no state until you join with it; the card then knows the hub until Hubchat restarts. The state is the one under **Settings > Hubs** (`hubStatusText`).
- **A click** opens `InviteFileModal`, for a hub you have too; only **Join** there redeems. The menu has **Join hub…** or **Open invite…**, and **Open in Orgtree** where this computer's Orgtree takes it ([orgtree-invites.md](orgtree-invites.md)), above the file's own entries (**Download**). Contact info's file list opens the same screen.
- **The normal file card stays** for a damaged file or a newer format (with a note), and while the file is being sent.
- **Hubchat Web** joins the same way, over HTTPS only; for a hub with only `http` addresses the card says so. **Download** saves the file in one step (`src/lib/inviteRead.ts`), where other files are fetched first and saved by **Open**. If the browser no longer counts the click, or the file can't be fetched at once, it takes those two steps too, and the card says **Saved · Open**.

## Settings UI

- In **Settings > Hubs**, each hub row uses an icon-only key button (`icon-btn` with `<Icon name="key" />`, no text or resting border, `.icon-btn:hover` background on hover) matching the adjacent **Remove hub** button: `title="Token"` / `aria-label="Token for hub <name>"` normally, and accented `icon-btn on` with `title="Set token"` / `aria-label="Set token for hub <name>"` when `state === "token_required"` (`src/components/Settings.tsx`).
- User-facing setup, token update, and queued-send behaviour: [Setting up Hubchat — Secure hubs](setup.md#secure-hubs).
