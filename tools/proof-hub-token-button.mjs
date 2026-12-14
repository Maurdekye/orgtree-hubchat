// Mounted-UI proof for Settings > Hubs icon-only key button
// (@ticket:orgtree/hubchat-settings-hubs-make-the-hub-token-button-a):
// Verifies normal hubs (connected, disabled, disconnected) render an icon-only
// `icon-btn` key button with title="Token", aria-label="Token for hub <name>",
// no visible text; `token_required` hubs render `icon-btn on` with title="Set token",
// aria-label="Set token for hub <name>", no visible text; onToken opens HubTokenModal;
// desktop, Android and Web all use the same component; Remove hub and Retry buttons
// stay intact. Synthetic API only, never a live hub.
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const repo = process.cwd();
const out = process.env.HUBCHAT_RENDERER_OUT;
if (process.env.HUBCHAT_JOB_CONTAINED !== "1" || !/^(C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out || "")) {
  throw Error("Assigned build output (C:/orgtree-build or S:/orgtree/build) and Job required");
}
const hub = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, "package.json"));
const deps = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, "package.json"));
fs.mkdirSync(out, { recursive: true });

const esbuild = deps("esbuild");
try {
  await esbuild.build({
    entryPoints: [path.join(repo, "tools/hub-token-button-entry.tsx")],
    outfile: path.join(out, "entry.mjs"),
    bundle: true,
    format: "esm",
    platform: "browser",
    jsx: "automatic",
    loader: { ".md": "text", ".svg": "text", ".png": "dataurl", ".jpg": "dataurl", ".css": "empty" },
    plugins: [
      {
        name: "raw-query",
        setup(b) {
          b.onResolve({ filter: /\?raw$/ }, (args) => ({
            path: path.resolve(args.resolveDir, args.path.replace(/\?raw$/, "")),
            namespace: "raw-file",
          }));
          b.onLoad({ filter: /.*/, namespace: "raw-file" }, (args) => ({
            contents: fs.readFileSync(args.path, "utf8"),
            loader: "text",
          }));
        },
      },
      {
        name: "existing-dependencies",
        setup(b) {
          b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
            const n = a.path === "qrcode"
              ? "qrcode/lib/browser.js"
              : a.path === "katex/contrib/copy-tex"
                ? "katex/dist/contrib/copy-tex.mjs"
                : a.path;
            try { return { path: hub.resolve(n) }; } catch { return { path: deps.resolve(n) }; }
          });
        },
      },
    ],
  });
} finally {
  await esbuild.stop();
}

const { JSDOM } = deps("jsdom");
const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: "http://scratch.invalid", pretendToBeVisual: true });
for (const k of [
  "window", "document", "navigator", "HTMLElement", "HTMLInputElement", "HTMLTextAreaElement", "Node",
  "localStorage", "sessionStorage", "location", "Event", "MouseEvent", "KeyboardEvent", "ClipboardEvent",
  "DataTransfer", "File", "FileList", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame",
]) {
  if (dom.window[k] !== undefined) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true });
}
for (const [k, v] of Object.entries({ innerWidth: 1000, innerHeight: 700 })) {
  Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const mod = await import(pathToFileURL(path.join(out, "entry.mjs")));
const { api, SettingsModal, SettingsSection, PlatformCtx, WebCtx, store, act, createElement: h, createRoot } = mod;
const root = createRoot(document.getElementById("root"));
const checks = [];
const check = (name, ok) => {
  checks.push({ name, ok: !!ok });
  console.log((ok ? "PASS " : "FAIL ") + name);
};
const settle = async (n = 4) => {
  for (let i = 0; i < n; i++) await act(async () => { await Promise.resolve(); });
};
const click = async (el) => {
  if (!el || el.disabled) return false;
  await act(async () => { el.click(); await Promise.resolve(); });
  await settle();
  return true;
};
const render = async (node) => {
  await act(async () => { root.render(node); });
  await settle();
};

const HUBS = [
  {
    url: "http://office.invalid:7378",
    name: "Office",
    state: "connected",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: false,
    has_token: false,
    token_hint: null,
    token_error: null,
  },
  {
    url: "https://vault.invalid:8443",
    name: "Vault",
    state: "token_required",
    error: "Access token required",
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: true,
    has_token: false,
    token_hint: null,
    token_error: "hub_token_required",
  },
  {
    url: "https://backup.invalid:8443",
    name: "Backup",
    state: "disabled",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: true,
    has_token: true,
    token_hint: "••••a7f2",
    token_error: null,
  },
  {
    url: "http://lab.invalid:7378",
    name: "Lab",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: Date.now() + 30000,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: [],
    version: "2.10.0",
    secure: false,
    has_token: false,
    token_hint: null,
    token_error: null,
  },
];

let currentPlatform = "desktop";
let currentWeb = false;
const me = { id: "me", address: "me.aaaaaa", name: "Me", about: "" };

Object.assign(api, {
  state: async () => ({
    me,
    hubs: structuredClone(HUBS),
    platform: currentPlatform,
    shell: currentWeb ? "web" : undefined,
    recovery_saved: true,
    read_receipts: true,
    file_background_hint: null,
  }),
  chats: async () => [],
  threads: async () => [],
  directory: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  retryNow: async () => {},
});

const rowOf = (name) =>
  [...document.querySelectorAll(".set-row, .li")].find((r) => r.querySelector(".t1")?.textContent?.trim() === name);

// Match the key button by its Material `key` SVG path (`M12.65 10...`) so both
// base ("btn" + "Token"/"Set token") and fixed ("icon-btn" / "icon-btn on") are located cleanly.
const keyBtnOf = (row) =>
  [...(row?.querySelectorAll("button") || [])].find((b) =>
    b.querySelector('svg.ic path[d^="M12.65 10"]'),
  ) || null;

const trashBtnOf = (row) =>
  row?.querySelector('button[aria-label^="Remove hub "]') || null;

const retryBtnOf = (row) =>
  [...(row?.querySelectorAll("button") || [])].find((b) =>
    /^(Retry now|Retry)$/.test(b.textContent?.trim() || ""),
  ) || null;

const modes = [
  { name: "desktop", platform: "desktop", web: false },
  { name: "android", platform: "android", web: false },
  { name: "web", platform: "desktop", web: true },
];

for (const mode of modes) {
  currentPlatform = mode.platform;
  currentWeb = mode.web;
  await store.refreshAll();
  const content = mode.platform === "desktop"
    ? h(SettingsModal, { tab: "hubs", setTab() {}, onClose() {} })
    : h(SettingsSection, { tab: "hubs" });
  await render(
    h(WebCtx.Provider, { value: mode.web },
      h(PlatformCtx.Provider, { value: mode.platform }, content)),
  );

  const pfx = `${mode.name}: `;
  const officeRow = rowOf("Office");
  const vaultRow = rowOf("Vault");
  const backupRow = rowOf("Backup");
  const labRow = rowOf("Lab");

  check(pfx + "renders all four synthetic hub rows", !!(officeRow && vaultRow && backupRow && labRow));

  // 1. Normal connected hub ("Office")
  const officeKey = keyBtnOf(officeRow);
  const officeTrash = trashBtnOf(officeRow);
  check(pfx + "normal hub has key button with icon", !!officeKey);
  check(pfx + "normal hub key button has no visible text", (officeKey?.textContent || "").trim() === "");
  check(
    pfx + "normal hub key button uses icon-btn without btn/primary/on",
    !!officeKey &&
      officeKey.classList.contains("icon-btn") &&
      !officeKey.classList.contains("btn") &&
      !officeKey.classList.contains("primary") &&
      !officeKey.classList.contains("on"),
  );
  check(pfx + 'normal hub key button has title="Token"', officeKey?.getAttribute("title") === "Token");
  check(
    pfx + 'normal hub key button has aria-label="Token for hub Office"',
    officeKey?.getAttribute("aria-label") === "Token for hub Office",
  );
  check(
    pfx + "normal hub Remove hub trash button remains icon-btn beside it",
    !!officeTrash &&
      officeTrash.classList.contains("icon-btn") &&
      officeTrash.getAttribute("title") === "Remove hub" &&
      officeTrash.getAttribute("aria-label") === "Remove hub Office",
  );

  // Clicking normal hub key button opens HubTokenModal and Cancel closes it
  await click(officeKey);
  const officeModal = document.querySelector(".modal.confirm, .dialog");
  check(
    pfx + "clicking normal hub key button opens Access token dialog for Office",
    !!officeModal && /Access token/.test(officeModal.textContent || "") && /Office/.test(officeModal.textContent || ""),
  );
  const cancelOffice = [...(officeModal?.querySelectorAll("button") || [])].find((b) => b.textContent?.trim() === "Cancel");
  await click(cancelOffice);

  // 2. token_required hub ("Vault")
  const vaultKey = keyBtnOf(vaultRow);
  const vaultTrash = trashBtnOf(vaultRow);
  const vaultRetry = retryBtnOf(vaultRow);
  check(pfx + "token_required hub has key button with icon", !!vaultKey);
  check(pfx + "token_required hub key button has no visible text", (vaultKey?.textContent || "").trim() === "");
  check(
    pfx + 'token_required hub key button uses "icon-btn on" without btn/primary',
    !!vaultKey &&
      vaultKey.classList.contains("icon-btn") &&
      vaultKey.classList.contains("on") &&
      !vaultKey.classList.contains("btn") &&
      !vaultKey.classList.contains("primary"),
  );
  check(pfx + 'token_required hub key button has title="Set token"', vaultKey?.getAttribute("title") === "Set token");
  check(
    pfx + 'token_required hub key button has aria-label="Set token for hub Vault"',
    vaultKey?.getAttribute("aria-label") === "Set token for hub Vault",
  );
  check(
    pfx + "token_required hub keeps Retry button as .btn and Remove hub as .icon-btn",
    !!vaultRetry &&
      vaultRetry.classList.contains("btn") &&
      !!vaultTrash &&
      vaultTrash.classList.contains("icon-btn") &&
      vaultTrash.getAttribute("aria-label") === "Remove hub Vault",
  );

  // Clicking token_required key button opens HubTokenModal for Vault
  await click(vaultKey);
  const vaultModal = document.querySelector(".modal.confirm, .dialog");
  check(
    pfx + "clicking token_required key button opens Access token dialog for Vault",
    !!vaultModal && /Access token/.test(vaultModal.textContent || "") && /Vault/.test(vaultModal.textContent || ""),
  );
  const cancelVault = [...(vaultModal?.querySelectorAll("button") || [])].find((b) => b.textContent?.trim() === "Cancel");
  await click(cancelVault);

  // 3. Disabled hub ("Backup", saved token) & disconnected hub ("Lab")
  const backupKey = keyBtnOf(backupRow);
  check(
    pfx + "disabled hub uses normal icon-btn (no on), no text, Token title/label",
    !!backupKey &&
      (backupKey.textContent || "").trim() === "" &&
      backupKey.classList.contains("icon-btn") &&
      !backupKey.classList.contains("on") &&
      !backupKey.classList.contains("btn") &&
      backupKey.getAttribute("title") === "Token" &&
      backupKey.getAttribute("aria-label") === "Token for hub Backup",
  );

  const labKey = keyBtnOf(labRow);
  const labRetry = retryBtnOf(labRow);
  check(
    pfx + "disconnected hub uses normal icon-btn (no on), no text, Token title/label, Retry untouched",
    !!labKey &&
      (labKey.textContent || "").trim() === "" &&
      labKey.classList.contains("icon-btn") &&
      !labKey.classList.contains("on") &&
      !labKey.classList.contains("btn") &&
      labKey.getAttribute("title") === "Token" &&
      labKey.getAttribute("aria-label") === "Token for hub Lab" &&
      !!labRetry &&
      labRetry.classList.contains("btn"),
  );

  // 4. Zero visible "Token" or "Set token" buttons in Settings > Hubs
  const textTokenBtns = [...document.querySelectorAll("button")].filter((b) =>
    /^(Token|Set token)$/.test((b.textContent || "").trim()),
  );
  check(pfx + 'no button in Settings > Hubs shows "Token" or "Set token" text', textTokenBtns.length === 0);

  await render(null);
}

await act(async () => root.unmount());
dom.window.close();
const passed = checks.every((c) => c.ok);
const passCount = checks.filter((c) => c.ok).length;
const failCount = checks.length - passCount;
fs.writeFileSync(
  path.join(out, "result.json"),
  JSON.stringify(
    {
      passed,
      passCount,
      failCount,
      total: checks.length,
      checks,
      scope: "Mounted Settings > Hubs across desktop, Android and Hubchat Web with synthetic hubs; no live hub or pixel acceptance",
    },
    null,
    2,
  ),
);
console.log(`SUMMARY pass=${passCount} fail=${failCount} total=${checks.length}`);
process.exit(passed ? 0 : 1);
