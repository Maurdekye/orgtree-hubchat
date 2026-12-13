# Android 17 Local Network Access

Hubchat compiles and targets Android SDK 37 (`compileSdk = 37`, `targetSdk = 37`).
On Android 17 (API 37+), Local Network Protection blocks sockets to LAN addresses
(`10/8`, `172.16/12`, `192.168/16`, `169.254/16`, `fc00::/7`, `fe80::/10`, `.local`,
and split-DNS hostnames resolving to them) unless `android.permission.ACCESS_LOCAL_NETWORK`
is declared and granted at runtime under the **Nearby devices** permission group.
VPN-routed traffic (`TRANSPORT_VPN`, such as Tailscale `100.64.0.0/10`, `fd7a:115c:a1e0::/48`,
and `*.ts.net`) is exempt.

## Invariants

- **Keep `targetSdk = 37` and declare `ACCESS_LOCAL_NETWORK` in `AndroidManifest.xml`.**
- **API 37+ gate only:** `LocalNetworkPermissionPolicy` always reports `"not_needed"` on API < 37
  (where `checkSelfPermission` returns `DENIED` for the unknown permission string).
- **Contextual prompt only (never cold-start):** `MainActivity.onCreate` and
  `startLocalNetworkWatch()` must never call `requestLocalNetworkPermission`. Prompt only when
  the user explicitly checks/joins a LAN hub or taps **Allow** / **Allow local network**.
- **LAN-target classifier (`crates/hubchat-core/src/local_net.rs`):**
  - Classifies literal private/link-local/ULA IPv4/IPv6 (including IPv4-mapped IPv6 and
    IPv6 zone IDs stripped before URL parsing), `.local` mDNS hosts, and bounded (2 s) DNS
    resolution of split-DNS hostnames.
  - Excludes Tailscale (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`, `*.ts.net`, and any host
    resolving to a Tailscale IP) and loopback (`localhost`, `127/8`, `::1`, `0.0.0.0`, `::`).
  - Never logs raw hostnames, URLs, or IP addresses.
- **VPN + LAN coexistence:**
  - Rust probe fast-fail (`commands.rs` `local_network_blocked_for`) and the Android interactive
    flows (`HubAdder`, `SetupFlow`, `JoinFlow`, `Onboarding`) only short-circuit before probing
    when `local_network_permission` is blocked AND `vpnActive() !== true`, preserving custom
    WireGuard/corporate VPNs and subnet routers reaching RFC 1918 space over `TRANSPORT_VPN`.
    When a VPN is active and the probe fails while permission is blocked (e.g. Tailscale is on
    but the target is on Wi-Fi LAN), the flow prompts (if `can_ask`) or shows the denial card
    and keeps `Try again` probing while the VPN remains active.
  - Saved-hub notices (`HubBanner` `data-why="local-network"` and `Settings > Hubs` `HubRow`)
    only appear for `disconnected` LAN hubs, so connected VPN hubs never show a banner while a
    disconnected LAN hub on a phone with Tailscale active still shows the local-network strip.
- **Soft/permanent denial & resume auto-retry:**
  - `can_ask`: **Local network access needed** card (**Allow local network** + **Try again**;
    `HubAdder` retains **Add anyway and keep trying**; `JoinLink` retains **Use another address**).
  - `denied_permanently`: **Local network access is off** card with path
    `Settings › Apps › Hubchat › Permissions › Nearby devices` and **Open app settings**
    (`openApp("app_settings")` -> `ACTION_APPLICATION_DETAILS_SETTINGS`).
  - `MainActivity.onResume()` dispatches `hc-resume` so `useOnResume` and
    `startLocalNetworkWatch()` re-check permission and auto-retry even when returning from
    split-screen/multi-window Android Settings where `visibilityState` stayed `"visible"`.

## Verification

- Rust unit tests: `cargo test --locked -p hubchat-core --lib local_net`
- Kotlin JVM policy tests: `LocalNetworkPermissionPolicyTest`
- Headless UI & contract tests: `node --test tools/android-local-network.test.mjs`
- Guide section contract: `node tools/guide-sections-check.ts`
- TypeScript check: `node tools/typecheck-in-place.mjs`
- Android debug compile: `cargo build --locked --target aarch64-linux-android` + Gradle `:app:assembleArm64Debug`
