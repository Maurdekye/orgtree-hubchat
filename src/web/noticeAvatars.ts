// A chat's avatar for its notifications: the service worker shows them, also with Hubchat closed, and reads it from here
// (web/sw.template.js `picture`). One entry per chat, under a made-up address of this app.
const CACHE = "hubchat-notice-avatars";

export async function keepNoticeAvatar(peer: string, png: string): Promise<void> {
  const c = await caches.open(CACHE);
  await c.put(new URL("notice-avatar/" + encodeURIComponent(peer), new URL("./", document.baseURI)).href, new Response(png));
}

/** Signing out and starting over leave none behind. */
export const forgetNoticeAvatars = (): Promise<unknown> => caches.delete(CACHE).catch(() => false);
