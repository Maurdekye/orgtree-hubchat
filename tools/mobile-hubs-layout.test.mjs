// Fast headless contract tests for the Hubchat mobile Hubs responsive card layout.
// Complements the real-layout Session 0 Electron proof (tools/proof-mobile-hubs-layout.mjs).
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const read = (rel) => fs.readFileSync(path.resolve(rel), "utf8");

test("HubRow markup provides responsive details/actions structure and preserves existing selectors", () => {
  const src = read("src/components/Settings.tsx");
  assert.match(src, /className=\{\(platform === "android" \? "li" : "set-row"\) \+ " hub-row"\}/, "HubRow keeps .li/.set-row and adds .hub-row");
  assert.match(src, /className="hub-main"/, "HubRow groups icon and text in .hub-main");
  assert.match(src, /className="hub-actions"/, "HubRow groups controls in .hub-actions");
  assert.match(src, /className="mono hub-url"/, "HubRow wraps hub URL in .hub-url");
  assert.match(src, /className="hub-details-sub"/, "HubRow wraps status and metadata in .hub-details-sub");
  assert.match(src, /className="hub-meta-sep"/, "HubRow marks inline separator for stacked suppression");
  assert.match(src, /className="card hub-card"/, "Android Hubs screen wraps each HubRow in .card.hub-card");
  // Existing test/a11y contracts stay intact
  assert.match(src, /label=\{"Enable hub " \+ h\.name\}/);
  assert.match(src, /aria-label=\{\(needTok \? "Set token for hub " : "Token for hub "\) \+ h\.name\}/);
  assert.match(src, /aria-label=\{"Remove hub " \+ h\.name\}/);
});

test("Styles prevent squished status dots and provide mobile container-query stacking + touch targets", () => {
  const appCss = read("src/styles/app.css");
  const mobileCss = read("src/styles/app-mobile.css");
  const desktopCss = read("src/styles/app-desktop.css");

  assert.match(appCss, /\.hubst\s+\.dot\s*\{[^}]*flex:\s*none/, "status dot has flex: none so narrow wrapping never squishes it");
  assert.match(appCss, /\.hub-row\s*\{[^}]*flex-wrap:\s*wrap/, "hub row supports intrinsic wrapping when squeezed");
  assert.match(appCss, /\.hub-row\s+\.t1[\s\S]*overflow-wrap:\s*anywhere/, "long hub names and URLs wrap cleanly");

  assert.match(mobileCss, /\.hub-card\s*\{[^}]*container-type:\s*inline-size/, "mobile hub card establishes an inline-size container");
  assert.match(mobileCss, /@container\s*\(max-width:\s*\d+px\)/, "mobile hub card stacks actions beneath details at narrow widths");
  assert.match(mobileCss, /\.li\.hub-row\s+\.hub-actions\s+\.icon-btn\s*\{[^}]*width:\s*44px[^}]*height:\s*44px/, "mobile key/remove buttons have 44x44 touch targets");
  assert.match(mobileCss, /\.card\s+\.li\.hub-row\s+\.hub-actions\s+\.btn\s*\{[^}]*min-height:\s*44px/, "mobile Retry/Allow/Open settings button has >= 44px touch height");
  assert.match(mobileCss, /\.li\.hub-row\s+\.hub-actions\s+\.switch::before\s*\{/, "mobile switch expands touch hit target");
  assert.match(mobileCss, /\.hub-card\s*>\s*\.li\.hub-row\s+\.hub-meta-sep\s*\{\s*display:\s*none;/, "stacked narrow cards drop the dangling middot separator");

  assert.match(desktopCss, /\.set-row\.hub-row\s*\{/, "desktop retains its dedicated hub-row rules");
});
