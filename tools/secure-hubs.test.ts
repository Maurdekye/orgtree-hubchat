// Phase 2C (Hubchat 1.8.0) red-first frontend tests for secure hubs helpers,
// status wording, and hub invite link parsing.
//   node --test tools/secure-hubs.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("secureHubs helper formats token_required status, summary, and classifies token/invite inputs", async () => {
  const mod = await import("../src/lib/secureHubs.ts");

  // Status wording for token_required
  assert.match(mod.tokenRequiredStatusText(null, null), /access token/i);
  assert.match(mod.tokenRequiredStatusText("hub_token_revoked", null), /revoked/i);
  assert.match(mod.tokenRequiredStatusText("hub_token_expired", null), /expired/i);
  assert.match(mod.tokenRequiredStatusText("hub_token_scope", null), /permission|scope|token/i);

  // Classify raw token vs invite vs hubchat://hub link
  assert.equal(mod.classifyCredentialInput("mht1_abc123"), "token");
  assert.equal(mod.classifyCredentialInput("mhi1_xyz789"), "invite");
  assert.equal(mod.classifyCredentialInput("  "), "empty");

  // Parse hubchat://hub?v=1&url=...&invite=... link
  const parsed = mod.parseHubInviteLink(
    "hubchat://hub?v=1&url=https%3A%2F%2Fhub.example.test%3A7378&invite=mhi1_secretcode123&name=Work%20Hub",
  );
  assert.deepEqual(parsed, {
    url: "https://hub.example.test:7378",
    invite: "mhi1_secretcode123",
    name: "Work Hub",
  });
  assert.equal(mod.parseHubInviteLink("https://hub.example.test:7378"), null);
  assert.equal(mod.parseHubInviteLink("hubchat://hub?v=2&url=https%3A%2F%2Fa&invite=mhi1_x"), null);
});

test("peers.ts handles token_required in hubStatusText, hubSummary, and hubCls", () => {
  const peersSrc = readFileSync(new URL("../src/lib/peers.ts", import.meta.url), "utf8");
  assert.match(peersSrc, /token_required/, "peers.ts must handle token_required HubState");
});

test("inviteFile helper parses canonical v1, address-less, and legacy 2.10.0 admin JSON and rejects invalid files", async () => {
  const mod = await import("../src/lib/inviteFile.ts");

  const canonical = mod.parseInviteFile(JSON.stringify({
    format: "orgtree-mailhub-invite",
    version: 1,
    invite: "mhi1_abc123456789",
    hubs: ["https://mailhub.example.test/"],
    hub_name: "Work Hub",
    hub_id: "hub-work-1",
    label: "Phone",
    expires_at: "2027-01-01T00:00:00Z",
  }));
  assert.equal(canonical.invite, "mhi1_abc123456789");
  assert.deepEqual(canonical.hubs, ["https://mailhub.example.test"]);
  assert.equal(canonical.hubName, "Work Hub");
  assert.equal(canonical.hubId, "hub-work-1");
  assert.equal(canonical.label, "Phone");
  assert.equal(canonical.legacyAdminJson, false);

  // Address-less file (optional hubs)
  const addressless = mod.parseInviteFile(JSON.stringify({
    format: "orgtree-mailhub-invite",
    version: 1,
    invite: "mhi1_nohub999",
    label: "Laptop",
  }));
  assert.deepEqual(addressless.hubs, []);
  assert.equal(addressless.hubId, null);
  assert.equal(addressless.legacyAdminJson, false);

  // Legacy 2.10.0 `invite create --json` output
  const legacy = mod.parseInviteFile(JSON.stringify({
    id: "inv_1",
    invite: "mhi1_legacy888",
    label: "Old CLI",
    kind: "member",
    max_uses: 1,
    uses: 0,
  }));
  assert.deepEqual(legacy.hubs, []);
  assert.equal(legacy.legacyAdminJson, true);
  assert.equal(legacy.label, "Old CLI");

  // Future version and >16 KiB refused
  assert.throws(
    () => mod.parseInviteFile(JSON.stringify({ format: "orgtree-mailhub-invite", version: 2, invite: "mhi1_v2" })),
    /update|version/i,
  );
  assert.throws(() => mod.parseInviteFile(" ".repeat(16 * 1024 + 1)), /too large|16/i);
  assert.equal(mod.isInviteFileName("work-hub.mailhub-invite"), true);
  assert.equal(mod.isInviteFileName("notes.txt"), false);
});

test("installers and manifests register .mailhub-invite under Open With without stealing OS default", () => {
  const nsh = readFileSync(new URL("../src-tauri/windows/installer-hooks.nsh", import.meta.url), "utf8");
  assert.match(nsh, /Software\\Classes\\Hubchat\.MailhubInvite/);
  assert.match(nsh, /Software\\Classes\\\.mailhub-invite\\OpenWithProgids/);
  assert.doesNotMatch(nsh, /WriteRegStr\s+SHCTX\s+"Software\\Classes\\\.mailhub-invite"\s+""\s+/i);
  assert.match(nsh, /NSIS_HOOK_POSTUNINSTALL/);
  assert.match(nsh, /SHChangeNotify/);

  const tauriConf = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  assert.equal(tauriConf.bundle?.fileAssociations, undefined, "do not use Tauri fileAssociations which overwrites Windows (Default)");

  const plist = readFileSync(new URL("../src-tauri/Info.plist", import.meta.url), "utf8");
  assert.match(plist, /mailhub-invite/);
  assert.match(plist, /<string>Alternate<\/string>/);

  const linux = readFileSync(new URL("../src-tauri/src/linux_scheme.rs", import.meta.url), "utf8");
  assert.match(linux, /application\/vnd\.orgtree\.mailhub-invite\+json/);
  assert.match(linux, /dev\.orgtree\.hubchat\.invite\.desktop/);

  const manifest = readFileSync(new URL("../src-tauri/gen/android/app/src/main/AndroidManifest.xml", import.meta.url), "utf8");
  assert.match(manifest, /android\.intent\.action\.SEND/);
  assert.match(manifest, /mailhub-invite/);
});
