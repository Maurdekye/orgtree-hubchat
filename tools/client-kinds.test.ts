// Client kinds & custom-kind filter tests (Hubchat 1.6.1, Mail hub 2.8.0 `client_kinds`).
//   node --test tools/client-kinds.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  isAgentKind, isCustomKindRaw, isOrgKind, isSystemKindRaw, kindBaseOf, kindCategoryOf, kindInfo, parseKind,
} from "../src/lib/kinds.ts";
import { chatList } from "../src/lib/threads.ts";
import { isOrgKind as refIsOrgKind, orefContext } from "../src/lib/orgtreeRefs.ts";
import type { ChatSummary, Message } from "../src/api";

test("parseKind classifies canonical, legacy, subtype and custom client kinds while preserving case", () => {
  assert.deepEqual(parseKind(""), { base: "person", subtype: null, raw: "person" });
  assert.deepEqual(parseKind(undefined), { base: "person", subtype: null, raw: "person" });
  assert.deepEqual(parseKind("person"), { base: "person", subtype: null, raw: "person" });
  assert.deepEqual(parseKind("Person/Family"), { base: "person", subtype: "Family", raw: "Person/Family" });
  assert.deepEqual(parseKind("agent"), { base: "agent", subtype: null, raw: "agent" });
  assert.deepEqual(parseKind("chat"), { base: "agent", subtype: null, raw: "chat" });
  assert.deepEqual(parseKind("Agent/CodeBot"), { base: "agent", subtype: "CodeBot", raw: "Agent/CodeBot" });
  assert.deepEqual(parseKind("chat/legacy-bot"), { base: "agent", subtype: "legacy-bot", raw: "chat/legacy-bot" });
  assert.deepEqual(parseKind("agent/org"), { base: "org", subtype: null, raw: "agent/org" });
  assert.deepEqual(parseKind("org"), { base: "org", subtype: null, raw: "org" });
  assert.deepEqual(parseKind("agent/org/Ops"), { base: "org", subtype: "Ops", raw: "agent/org/Ops" });
  assert.deepEqual(parseKind("org/Ops/Tier2"), { base: "org", subtype: "Ops/Tier2", raw: "org/Ops/Tier2" });
  assert.deepEqual(parseKind("system"), { base: "system", subtype: null, raw: "system" });
  assert.deepEqual(parseKind("SYSTEM"), { base: "system", subtype: null, raw: "SYSTEM" });
  assert.deepEqual(parseKind("System/Weather"), { base: "system", subtype: "Weather", raw: "System/Weather" });
  assert.deepEqual(parseKind("SYSTEM/ci/deploy"), { base: "system", subtype: "ci/deploy", raw: "SYSTEM/ci/deploy" });
  assert.deepEqual(parseKind("Bridge/Slack"), { base: "custom", subtype: null, raw: "Bridge/Slack" });
});

test("kindInfo displays subtype suffixes on cards and full context in tooltips / descriptions", () => {
  const bareOrg = kindInfo("agent/org");
  assert.equal(bareOrg.label, "Orgtree org");
  assert.equal(bareOrg.cls, "k-org");
  assert.equal(bareOrg.icon, "org");

  const subOrg = kindInfo("agent/org/Ops");
  assert.equal(subOrg.label, "Ops");
  assert.equal(subOrg.full, "Orgtree org · agent/org/Ops");
  assert.equal(subOrg.cls, "k-org");
  assert.ok(subOrg.what.includes("agent/org/Ops"));

  const bareAgent = kindInfo("agent");
  assert.equal(bareAgent.label, "Agent");
  assert.equal(bareAgent.cls, "k-chat");
  assert.equal(bareAgent.icon, "terminal");

  const subAgent = kindInfo("agent/Triage");
  assert.equal(subAgent.label, "Triage");
  assert.equal(subAgent.full, "Agent · agent/Triage");
  assert.equal(subAgent.cls, "k-chat");

  const subPerson = kindInfo("person/VIP");
  assert.equal(subPerson.label, "VIP");
  assert.equal(subPerson.full, "Person · person/VIP");
  assert.equal(subPerson.cls, "k-person");

  const bareSystem = kindInfo("system");
  assert.equal(bareSystem.label, "System");
  assert.equal(bareSystem.short, "System");
  assert.equal(bareSystem.full, "System");
  assert.equal(bareSystem.cls, "k-system");
  assert.equal(bareSystem.icon, "memory");

  const subSystem = kindInfo("system/Weather");
  assert.equal(subSystem.label, "Weather");
  assert.equal(subSystem.short, "Weather");
  assert.equal(subSystem.full, "System · system/Weather");
  assert.equal(subSystem.cls, "k-system");
  assert.equal(subSystem.icon, "memory");
  assert.ok(subSystem.what.includes("system/Weather"));

  const custom = kindInfo("Bridge/Slack");
  assert.equal(custom.label, "Bridge/Slack");
  assert.equal(custom.cls, "k-custom");
  assert.equal(custom.icon, "label");
  assert.ok(custom.what.includes("Bridge/Slack"));
});

test("kind predicates and chatList Systems / Other filters bucket kinds separately", () => {
  const kinds: Record<string, string> = {
    "acme.111111": "agent/org/ops",
    "bot.222222": "agent/worker",
    "ann.333333": "person/family",
    "weather.555555": "system/Weather",
    "bridge.444444": "Bridge/Slack",
  };
  assert.equal(isOrgKind(kinds["acme.111111"]), true);
  assert.equal(isAgentKind(kinds["acme.111111"]), true);
  assert.equal(isAgentKind(kinds["bot.222222"]), true);
  assert.equal(isOrgKind(kinds["bot.222222"]), false);
  assert.equal(isAgentKind(kinds["weather.555555"]), false);
  assert.equal(isOrgKind(kinds["weather.555555"]), false);
  assert.equal(isSystemKindRaw(kinds["weather.555555"]), true);
  assert.equal(isCustomKindRaw(kinds["weather.555555"]), false);
  assert.equal(kindBaseOf(kinds["weather.555555"]), "system");
  assert.equal(kindCategoryOf(kinds["weather.555555"]), "systems");
  assert.equal(isCustomKindRaw(kinds["bridge.444444"]), true);
  assert.equal(kindBaseOf(kinds["ann.333333"]), "person");

  const chat = (peer: string, min: number): ChatSummary => ({
    peer,
    last: { id: peer, peer, created_at: new Date(Date.UTC(2026, 11, 5, 10, min)).toISOString() } as Message,
    unread: 0,
    needs_answer: 0,
  });
  const chats = [
    chat("acme.111111", 5),
    chat("bot.222222", 4),
    chat("ann.333333", 3),
    chat("weather.555555", 2),
    chat("bridge.444444", 1),
  ];
  const run = (filter: "all" | "agents" | "people" | "systems" | "other") =>
    chatList({
      chats,
      threads: [],
      open: null,
      folded: new Set(),
      filter,
      q: "",
      name: (a) => a,
      agent: (a) => isAgentKind(kinds[a]),
      category: (a) => kindCategoryOf(kinds[a]),
    });

  const all = run("all");
  assert.deepEqual(all.counts, { all: 5, agents: 2, people: 1, systems: 1, other: 1, feeds: 0 });
  assert.deepEqual(run("agents").rows.map((r) => r.peer), ["acme.111111", "bot.222222"]);
  assert.deepEqual(run("people").rows.map((r) => r.peer), ["ann.333333"]);
  assert.deepEqual(run("systems").rows.map((r) => r.peer), ["weather.555555"]);
  assert.deepEqual(run("other").rows.map((r) => r.peer), ["bridge.444444"]);
});

test("Orgtree deep links inherit for agent/org and agent/org/* subtypes", () => {
  for (const kind of ["org", "agent/org", "agent/org/ops", "ORG/Lab"]) {
    assert.equal(refIsOrgKind(kind), true, kind);
    const ctx = orefContext({
      peer: "acme.ann.111111",
      peerKind: kind,
      peerName: "Acme",
      outgoing: false,
      desktop: true,
      links: true,
      orgs: [{ slug: "acme", name: "Acme", address: "acme.ann.111111" }],
    });
    assert.equal(ctx.opens("acme"), true, kind);
    assert.equal(ctx.nodes?.slug, "acme", kind);
  }
  for (const kind of ["agent", "agent/worker", "person", "system", "system/org", "Bridge/Slack"]) {
    assert.equal(refIsOrgKind(kind), false, kind);
  }
});

test("desktop and mobile Chats filter bars wrap so Systems and Other never clip", () => {
  const desktopCss = readFileSync(new URL("../src/styles/desktop.css", import.meta.url), "utf8");
  const mobileCss = readFileSync(new URL("../src/styles/mobile.css", import.meta.url), "utf8");

  const desktopFilters = desktopCss.match(/(?:^|\n)\.filters\s*\{([^}]*)\}/);
  assert.ok(desktopFilters, "expected top-level .filters rule in src/styles/desktop.css");
  assert.match(desktopFilters[1], /\bflex-wrap\s*:\s*wrap\b/, "desktop .filters must wrap inside the 336px sidebar");

  const desktopChip = desktopCss.match(/(?:^|\n)\.fchip\s*\{([^}]*)\}/);
  assert.ok(desktopChip, "expected .fchip rule in src/styles/desktop.css");
  assert.match(desktopChip[1], /\bwhite-space\s*:\s*nowrap\b/, "desktop .fchip label and count stay on one line");

  const mobileFilters = mobileCss.match(/(?:^|\n)\.fchips\s*\{([^}]*)\}/);
  assert.ok(mobileFilters, "expected top-level .fchips rule in src/styles/mobile.css");
  assert.match(mobileFilters[1], /\bflex-wrap\s*:\s*wrap\b/, "mobile .fchips must wrap on narrow screens");

  const mobileChip = mobileCss.match(/(?:^|\n)\.fchip\s*\{([^}]*)\}/);
  assert.ok(mobileChip, "expected .fchip rule in src/styles/mobile.css");
  assert.match(mobileChip[1], /\bwhite-space\s*:\s*nowrap\b/, "mobile .fchip label stays on one line");

  const mobileDir = mobileCss.match(/(?:^|\n)\.fchips\.dir-f\s*\{([^}]*flex-wrap[^}]*)\}/);
  assert.ok(mobileDir, "mobile Directory .fchips.dir-f keeps its explicit horizontal scroll override");
  assert.match(mobileDir[1], /\bflex-wrap\s*:\s*nowrap\b/);
  assert.match(mobileDir[1], /\boverflow-x\s*:\s*auto\b/);
});
