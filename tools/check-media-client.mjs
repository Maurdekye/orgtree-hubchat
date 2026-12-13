// The Android hcmedia WebViewClient (src-tauri/gen/android/.../MediaWebViewClient.kt) intercepts hcmedia.localhost
// in-process with a lazy seekable InputStream and forwards every other call wry's RustWebViewClient overrides, by
// delegation, so IPC currentUrl tracking, navigation overrides, and error recovery work unchanged.
// Sibling of tools/check-fullscreen-client.mjs. Read against the wry that Cargo.lock pins.
//   node tools/check-media-client.mjs [repo]   (default: the current folder)
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';

const repo = resolve(process.argv[2] || '.');
const results = [];
const check = (name, ok, detail = '') => { results.push(!!ok); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${ok || !detail ? '' : ' — ' + detail}`); };
const app = join(repo, 'src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat');
const OURS = join(app, 'MediaWebViewClient.kt'), MAIN = join(app, 'MainActivity.kt');
const PROGUARD = join(repo, 'src-tauri/gen/android/app/proguard-rules.pro');

const lock = readFileSync(join(repo, 'Cargo.lock'), 'utf8');
const version = /\[\[package\]\]\s*name = "wry"\s*version = "([^"]+)"/.exec(lock)?.[1];
const registry = join(process.env.CARGO_HOME || join(homedir(), '.cargo'), 'registry', 'src');
const candidates = [
  ...(version && existsSync(registry) ? readdirSync(registry).map((d) => join(registry, d, `wry-${version}`, 'src/android/kotlin/RustWebViewClient.kt')) : []),
  join(app, 'generated/RustWebViewClient.kt'),
];
const WRY = candidates.find(existsSync);
check(`wry's webview client is found (wry ${version} in Cargo.lock)`, !!WRY, candidates.join(', '));
console.log(`INFO wry's client: ${WRY ?? 'none'}`);

/** The class's own `override fun name(params)[: R] [= body | { body }]` (top-level class members: 2 or 4 spaces in). */
function overrides(src) {
  const out = [];
  const re = /^ {2,4}override fun (\w+)\s*\(([^)]*)\)\s*(?::\s*([\w.<>?, ]+?))?\s*(=|\{)/gm;
  for (let m; (m = re.exec(src));) {
    const params = m[2].split(/,(?![^<]*>)/).map((p) => p.trim()).filter(Boolean).map((p) => {
      const [n, ...t] = p.split(':');
      return { name: n.trim(), type: t.join(':').replace(/\s+/g, '') };
    });
    let body;
    if (m[4] === '=') {
      const rest = src.slice(re.lastIndex);
      const end = rest.search(/\n\s*(override |fun |private |\/\/|\}\s*$)/);
      body = (end < 0 ? rest : rest.slice(0, end)).trim();
    } else {
      let depth = 1, i = re.lastIndex;
      while (depth && i < src.length) { if (src[i] === '{') depth++; else if (src[i] === '}') depth--; i++; }
      body = src.slice(re.lastIndex, i - 1).trim();
    }
    out.push({ name: m[1], params, sig: m[1] + '(' + params.map((p) => p.type).join(',') + ')', body });
  }
  return out;
}

const ours = existsSync(OURS) ? overrides(readFileSync(OURS, 'utf8')) : [];
check('the media WebViewClient exists', existsSync(OURS), OURS);
const theirs = WRY ? overrides(readFileSync(WRY, 'utf8')) : [];
console.log(`INFO wry overrides ${theirs.length}: ${theirs.map((o) => o.sig).join(' ')}`);
const sigs = (list) => list.map((o) => o.sig).sort();
const missing = sigs(theirs).filter((s) => !sigs(ours).includes(s)), extra = sigs(ours).filter((s) => !sigs(theirs).includes(s));
check("it overrides exactly wry's methods, with the same parameter types", theirs.length > 0 && !missing.length && !extra.length,
  `missing ${JSON.stringify(missing)}, extra ${JSON.stringify(extra)}`);

const INTERCEPT = 'shouldInterceptRequest';
const forwarded = ours.filter((o) => o.name !== INTERCEPT);
const delegates = (o) => {
  const call = `inner.${o.name}(${o.params.map((p) => p.name).join(', ')})`;
  const body = o.body.replace(/\s+/g, ' ').trim();
  return body === call;
};
const copied = forwarded.filter((o) => !delegates(o));
check("each non-intercept override is one call to wry's client with the same parameters, in order",
  forwarded.length === theirs.length - 1 && !copied.length,
  JSON.stringify(copied.map((o) => ({ [o.name]: o.body }))));

const intercept = ours.find((o) => o.name === INTERCEPT);
check('shouldInterceptRequest intercepts hcmedia and delegates all other requests to inner',
  !!intercept && /isHcMediaRequest\(/.test(intercept.body) && /inner\.shouldInterceptRequest\(view,\s*request\)/.test(intercept.body),
  intercept?.body ?? 'missing');

const main = existsSync(MAIN) ? readFileSync(MAIN, 'utf8') : '';
const hook = /override fun onWebViewCreate\(webView: android\.webkit\.WebView\) \{\s*super\.onWebViewCreate\(webView\)([\s\S]*?)\n  \}\n/.exec(main)?.[1] ?? '';
check("MainActivity installs it once wry's client is set (posted from onWebViewCreate)",
  /webView\.post \{ MediaWebViewClient\.install\(webView\) \}/.test(hook), hook.slice(0, 300));

const proguard = existsSync(PROGUARD) ? readFileSync(PROGUARD, 'utf8') : '';
check('proguard keeps MediaWebViewClient JNI entry points',
  proguard.includes('-keep class dev.orgtree.hubchat.MediaWebViewClient { *; }')
  && proguard.includes('-keep class dev.orgtree.hubchat.MediaWebViewClient$Companion { *; }'));

const passed = results.filter(Boolean).length;
console.log(`${passed}/${results.length} passed`);
process.exitCode = passed === results.length ? 0 : 1;
