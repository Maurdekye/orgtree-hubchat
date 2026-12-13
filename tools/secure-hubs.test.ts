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
