# One message through several hubs

Receiving only (1.10.0-alpha.3). The hub side is the Mail hub's
`docs/multi-hub-v1.md`. There is no setting: a hub that advertises multi-hub
delivery on `/healthz` is used for it, any other hub gets the requests it
always got.

- **Announcing.** Where the hub offers `device_routes_v1` and its key is
  trusted, sync carries `receiver_dedup_v1` and `routes` (a random name for
  this installation, the same on all of the account's hubs, and a number that
  grows with each connection). A hub counts a device when a receive finishes,
  so the first announced one doesn't wait. A 422 drops the announcement and
  sync goes on from the same place.
- **The hub's key.** Remembered from the hub's own answer on the first
  signed-in connection, per hub id (`route_trust.rs`, `learn_route_key`), with
  how it was accepted (`route.pin_source.<id>`). Never from a message, a
  receipt or another hub. Only a change signed by the saved key replaces it.
- **A key that changed unsigned.** The old key stays. The hub isn't announced
  to and its copies lose their multi-hub fields as they arrive
  (`single_hub_view`), so everything after treats them as ordinary mail; held
  copies are released the same way. The saved key coming back ends it.
- **Removing a hub.** When its last address goes, the next first connection may
  bring another key. Until then the old key still checks what old messages say.
- **Message info.** The missing-routes warning is for a multi-hub message whose
  hub list isn't final, never for an ordinary one.

Tests: `route_first_key_tests.rs`, and `tests/multihub_real_hub.rs` against two
real hubs (`--ignored`; needs a hub built with the `multihub` feature).
