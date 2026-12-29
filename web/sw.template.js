// Hubchat Web's service worker (spec R6.1, "Updates" and "Offline").
// tools/web-sw.mjs writes sw.js from this file at build time, with the build's
// version, a hash of its files, and their list.
//
// It keeps the app's files so Hubchat opens without a network, and holds a
// newer build back until the person taps Update. It never sees the identity
// and never calls a hub (R3.3): requests to other origins pass untouched.
// It also shows the notifications a hub pushes (R4.6): what to show comes
// in the push itself, already worded by the hub.
const VERSION = "__VERSION__";
const BUILD = "__BUILD__";
const FILES = __FILES__;
const CACHE = "hubchat-web-" + BUILD;
const at = (path) => new URL(path, self.registration.scope).href;

self.addEventListener("install", (e) => {
  // no skipWaiting: a newer build waits until the app asks for it
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES.map(at))));
});

self.addEventListener("activate", (e) => {
  e.waitUntil((async () => {
    for (const k of await caches.keys()) if (k.startsWith("hubchat-web-") && k !== CACHE) await caches.delete(k);
    await self.clients.claim();
  })());
});

/** The server's settings: fresh when it answers, else the last copy. */
async function settings(request) {
  const c = await caches.open(CACHE);
  try {
    const r = await fetch(request);
    if (r.ok) await c.put(at("config.json"), r.clone());
    return r;
  } catch {
    return (await c.match(at("config.json"))) || Response.error();
  }
}

self.addEventListener("fetch", (e) => {
  const r = e.request;
  if (r.method !== "GET") return;
  const scope = new URL(self.registration.scope);
  const u = new URL(r.url);
  if (u.origin !== scope.origin || !u.pathname.startsWith(scope.pathname)) return;
  const rel = u.pathname.slice(scope.pathname.length);
  if (rel === "config.json") { e.respondWith(settings(r)); return; }
  // the app is one page: every navigation inside it is index.html
  const file = r.mode === "navigate" || rel === "" ? "index.html" : rel;
  if (!FILES.includes(file)) return;
  e.respondWith(caches.open(CACHE).then(async (c) => (await c.match(at(file))) || fetch(r)));
});

/** What a push says: the hub's JSON (docs: Mail hub, "Web Push for browsers").
 *  A `clear: true` retraction push (Mail hub 2.9.0, opt-in `cancel_send: true`)
 *  closes matching notifications and updates the app badge without showing any
 *  cancellation notice. Any other push shows a notification. */
function parsePush(data) {
  let p = null;
  try { p = data ? data.json() : null; } catch { /* not JSON */ }
  if (p && p.web_push === 8030 && p.clear === true) {
    const tags = Array.isArray(p.tags) ? p.tags.filter((t) => typeof t === "string") : [];
    const badge = typeof p.app_badge === "number" ? p.app_badge : null;
    return { clear: true, tags, badge };
  }
  let n = null, badge = null;
  if (p && p.web_push === 8030 && p.notification && typeof p.notification.title === "string") {
    n = p.notification;
    badge = p.app_badge;
  }
  const scope = self.registration.scope;
  // only this app's own pages are opened, whatever the push says
  const to = n && typeof n.navigate === "string" && n.navigate.startsWith(scope) ? n.navigate : scope;
  const silent = !!(n && n.silent === true);
  const options = {
    body: n && typeof n.body === "string" ? n.body : "New message",
    tag: n && typeof n.tag === "string" ? n.tag : "hc-new",
    // a chat's next message replaces its notification (the tag) and alerts again;
    // a silent replacement after cancel swaps quietly with silent: true, renotify: false
    renotify: !silent,
    ...(silent ? { silent: true } : {}),
    data: { navigate: to },
  };
  return {
    clear: false,
    title: n ? n.title : "Hubchat",
    options,
    badge: typeof badge === "number" ? badge : null,
  };
}

/** The chat's avatar as the page drew it (src/web/noticeAvatars.ts), or the app's icon. A thread without its own shows
 *  its contact's. The page an address opens says which chat it is. */
async function picture(navigate) {
  try {
    const [, kind, ...rest] = new URL(navigate).hash.replace(/^#/, "").split("/").map(decodeURIComponent);
    const keys = kind === "feed" ? ["#" + rest.join("/")] : kind === "chat" ? [rest.join("/"), rest[0]] : [];
    const c = await caches.open("hubchat-notice-avatars");
    for (const k of keys) {
      const kept = await c.match(at("notice-avatar/" + encodeURIComponent(k)));
      const png = kept && await kept.text();
      if (png && png.startsWith("data:image/png;base64,")) return png;
    }
  } catch { /* no picture is no reason to show no notification */ }
  return at("icons/icon-192.png");
}

async function applyBadge(badge) {
  if (badge === null) return;
  try {
    if (badge === 0 && self.navigator.clearAppBadge) await self.navigator.clearAppBadge();
    else if (self.navigator.setAppBadge) await self.navigator.setAppBadge(badge);
  } catch { /* no badge here */ }
}

self.addEventListener("push", (e) => {
  const p = parsePush(e.data);
  e.waitUntil((async () => {
    if (p.clear) {
      if (self.registration.getNotifications) {
        for (const tag of p.tags) {
          for (const existing of await self.registration.getNotifications({ tag })) existing.close();
        }
      }
      await applyBadge(p.badge);
      return;
    }
    await self.registration.showNotification(p.title, { ...p.options, icon: await picture(p.options.data.navigate) });
    await applyBadge(p.badge);
  })());
});

// A tapped notification: the open app comes to the front and opens the chat; else the app opens there.
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const to = (e.notification.data && e.notification.data.navigate) || self.registration.scope;
  e.waitUntil((async () => {
    const open = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const mine = open.find((c) => c.url.startsWith(self.registration.scope));
    if (mine) {
      mine.postMessage({ t: "open", navigate: to });
      try { await mine.focus(); } catch { /* the browser decides */ }
      return;
    }
    await self.clients.openWindow(to);
  })());
});

// The browser replaced or dropped the subscription: an open app makes a new one and tells the
// hubs; a closed one does at its next start (src/web/push.ts).
self.addEventListener("pushsubscriptionchange", (e) => {
  e.waitUntil((async () => {
    for (const c of await self.clients.matchAll({ type: "window", includeUncontrolled: true })) c.postMessage({ t: "push-changed" });
  })());
});

self.addEventListener("message", (e) => {
  if (e.data === "update") void self.skipWaiting();
  else if (e.data === "version" && e.ports[0]) e.ports[0].postMessage({ version: VERSION, build: BUILD });
});
