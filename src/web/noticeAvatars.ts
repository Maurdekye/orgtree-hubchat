// A chat's avatar for its notifications: the service worker shows them, also with Hubchat closed, and reads it from here
// (web/sw.template.js `picture`). One entry per chat, under a made-up address of this app.
const CACHE = "hubchat-notice-avatars";

const FROM = "x-drawn-from";
/** From the first look at what is kept until signing out: a drawing still under way must not come back after that. */
let signedIn = false;
const at = (peer: string) => new URL("notice-avatar/" + encodeURIComponent(peer), new URL("./", document.baseURI)).href;

export const noticeAvatars = {
  async kept(): Promise<Record<string, string>> {
    signedIn = true;
    const c = await caches.open(CACHE), out: Record<string, string> = {};
    for (const r of await c.keys()) {
      const from = (await c.match(r))?.headers.get(FROM);
      out[decodeURIComponent(r.url.slice(r.url.lastIndexOf("/") + 1))] = decodeURIComponent(from ?? "");
    }
    return out;
  },
  async keep(peer: string, png: string, from: string): Promise<void> {
    const c = await caches.open(CACHE);
    if (!signedIn) throw new Error("signed out");
    await c.put(at(peer), new Response(png, { headers: { [FROM]: encodeURIComponent(from) } }));
  },
  async drop(peer: string): Promise<void> {
    await (await caches.open(CACHE)).delete(at(peer));
  },
};

/** Signing out and starting over leave none behind. */
export const forgetNoticeAvatars = (): Promise<unknown> => {
  signedIn = false;
  return caches.delete(CACHE).catch(() => false);
};
