// A feed mention's chip in a message (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5, mockup section 5).
//
// md() writes each `@feed:` token as an a.oref.fref carrying the token (lib/feedRefs.ts `feedChipHtml`): that HTML is
// sanitized and set with dangerouslySetInnerHTML, so the chip's mark lives outside it, as the contact mentions' marks
// do (MentionMark.tsx): a host is placed in each link after every render and a portal draws into it. The core says
// what each mention is (`api.feedRefs`, one request per message for all its chips; it caches the answers and tells
// us with `feed_refs` when one changes, so this file keeps no cache). A feed of the list shows the list's name and
// picture instead (`heldFeedRef`): the core keeps its answer, the list follows renames and pictures. The token stays the link's text, out of sight
// (.otok), so a copied selection is the mention as written; the name and the letters are drawn by CSS.
//
// A click opens the feed INSPECTED (B1's `openFeed`: it joins the list as inspected and is never subscribed), then
// the layout shows it (`onOpenFeed`, B3's navigation). A chip that can't open opens nothing: its hover says why, and
// on Android a tap says it.
import { useEffect, useLayoutEffect, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { api, type FeedRef, type Message } from "../api";
import { feedChipView, feedOpenFailText, feedRefAsks, feedToastText, heldFeedRef, parseFeedToken } from "../lib/feedRefs";
import { initials } from "../lib/format";
import type { MenuEntry } from "../lib/ctxmenu";
import { useFeedPicture, useOnScreen } from "../lib/pictures";
import { useFeeds, useSnap } from "../lib/store";
import { errText } from "../lib/native";
import { copyMentionEntry } from "./ChatList";

// `feed_refs` (an answer changed), a hub that comes or goes and a re-attach: every chip on screen asks again
let refsTick = 0;
const refsSubs = new Set<() => void>();
let listening = false;
function onRefsChanged(f: () => void): () => void {
  if (!listening) {
    listening = true;
    void api.onEvent((e) => {
      if (e.type !== "feed_refs" && e.type !== "hub" && e.type !== "attached") return;
      refsTick++;
      refsSubs.forEach((g) => g());
    }).catch(() => { listening = false; });
  }
  refsSubs.add(f);
  return () => { refsSubs.delete(f); };
}
/** How many mounted messages listen for the core's answers (the mounted proof: only those with feed mentions). */
export const feedMentionListeners = (): number => refsSubs.size;

/** The chip's mark: the small hexagon (picture, else letters) or, when it can't open, the grey dot; then the name. It
 *  also sets what the link itself says and does. */
function FeedChip({ anchor, token, answer: core }: { anchor: HTMLElement; token: string; answer: FeedRef | undefined }) {
  const hubs = useSnap().state?.hubs;
  // a feed of the list: its name and picture as the list holds them now (the row's and the header's source)
  const feeds = useFeeds();
  const held = core?.key ? feeds.find((f) => f.key === core.key) : undefined;
  const answer = heldFeedRef(core, held);
  const t = parseFeedToken(token);
  const view = t ? feedChipView(t, answer, (url) => hubs?.find((h) => h.url === url)?.name || url || "") : null;
  // a feed that isn't in your list: its picture by the hub's picture_at, asked once the chip is on screen (K68)
  const onScreen = useOnScreen(view?.open && !held ? anchor : null);
  const src = useFeedPicture(view?.open ? view.key : null, view?.open ? answer?.picture ?? null : null,
    view?.open && !held ? { at: answer?.picture_at, onScreen } : undefined);
  const [failed, setFailed] = useState<string | null>(null);
  useLayoutEffect(() => {
    anchor.classList.toggle("on", !!view?.open);
    anchor.classList.toggle("off", !!view && !view.open);
    if (view) anchor.title = view.title; else anchor.removeAttribute("title");
    // what a click needs, and keyboard reach for a chip that opens (md()'s HTML carries none of this)
    if (view?.open && view.key && view.hub) {
      anchor.dataset.fkey = view.key; anchor.dataset.fhub = view.hub; anchor.dataset.fslug = view.slug;
      anchor.tabIndex = 0; anchor.setAttribute("role", "link");
    } else {
      delete anchor.dataset.fkey; delete anchor.dataset.fhub; delete anchor.dataset.fslug;
      anchor.removeAttribute("tabindex"); anchor.removeAttribute("role");
    }
    // Copy mention: as you'd write it, since a short name is only as clear as its writer's hubs make it
    if (answer?.own_mention) anchor.dataset.fown = answer.own_mention; else delete anchor.dataset.fown;
    if (view) anchor.setAttribute("aria-label", view.text + ", " + token); else anchor.removeAttribute("aria-label");
    if (view && !view.open) anchor.setAttribute("aria-disabled", "true"); else anchor.removeAttribute("aria-disabled");
  }, [anchor, token, view?.open, view?.title, view?.text, view?.key, view?.hub, view?.slug, answer?.own_mention]);
  if (!view) return null;
  const shown = src && src !== failed ? src : null;
  return (
    <>
      {view.open
        ? <span className="fav" data-initials={shown ? undefined : initials(view.initialsOf)}>{shown ? <img src={shown} alt="" onError={() => setFailed(shown)} /> : null}</span>
        : <span className="fmark mdot" />}
      <span className="fname" data-name={view.text} />
    </>
  );
}

interface Host { host: HTMLElement; anchor: HTMLElement; token: string }

/** Chips for every feed mention inside `root`, in the message `m` (its hub and its writer say which hub a mention means:
 *  feedRefs.ts `feedRefAsks`). Render the result inside the element whose handlers should see clicks on a chip. */
export function useFeedMentionMarks(root: RefObject<HTMLElement | null>, m: Message): ReactNode[] {
  const [hosts, setHosts] = useState<Host[]>([]);
  useLayoutEffect(() => {
    const links = root.current ? [...root.current.querySelectorAll<HTMLElement>("a.oref.fref[data-oref]")] : [];
    const next = links.map((anchor) => {
      let host = anchor.firstElementChild as HTMLElement | null;
      if (!host?.classList.contains("fmark-host")) {
        host = document.createElement("span");
        host.className = "fmark-host";
        host.setAttribute("aria-hidden", "true");
        // the mention as written, kept as the link's text (and its copy)
        const keep = document.createElement("span");
        keep.className = "otok";
        keep.append(...anchor.childNodes);
        anchor.append(host, keep);
      }
      return { host, anchor, token: anchor.dataset.oref || "" };
    });
    setHosts((prev) => (prev.length === next.length && prev.every((p, i) => p.host === next[i].host && p.token === next[i].token) ? prev : next));
  });
  // what the core says about this message's mentions: one request for all of them, again when an answer changed
  const [answers, setAnswers] = useState<{ ask: string; refs: Map<string, FeedRef> } | null>(null);
  const [tick, setTick] = useState(refsTick);
  const tokens = [...new Set(hosts.map((h) => h.token).filter(Boolean))].sort();
  // only a message with feed mentions listens (each event re-renders every listener); one that starts listening late
  // catches up with what it missed
  const listens = tokens.length > 0;
  useEffect(() => {
    if (!listens) return;
    setTick(refsTick);
    return onRefsChanged(() => setTick(refsTick));
  }, [listens]);
  const asks = tokens.length ? feedRefAsks(tokens, m) : [], ask = JSON.stringify(asks);
  useEffect(() => {
    if (!asks.length) return;
    let live = true;
    api.feedRefs(asks).then((list) => {
      if (live) setAnswers({ ask, refs: new Map(list.map((r) => [r.mention, r])) });
    }, (e) => console.warn("hc_feed_refs", e));
    return () => { live = false; };
    // `asks` is `ask`'s content
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ask, tick]);
  const refs = answers?.ask === ask ? answers.refs : null;
  return hosts.map((h, i) => createPortal(<FeedChip anchor={h.anchor} token={h.token} answer={refs?.get(h.token)} />, h.host, i + ":" + h.token));
}

/** A click (or Enter) on a feed chip: open it inspected, then show it. One that can't open: on Android its reason as
 *  a toast (the hover says it on desktop). */
export function openFeedChip(chip: HTMLElement, onOpenFeed: ((key: string) => void) | undefined, android: boolean, toast: (text: string) => void): void {
  const { fhub, fslug } = chip.dataset;
  if (!fhub || !fslug) { if (android && chip.title) toast(feedToastText(chip.title)); return; }
  void api.openFeed(fhub, fslug).then((res) => {
    if (res.result === "opened") onOpenFeed?.(res.feed.key);
    else toast(feedOpenFailText(res));
  }, (e) => toast(errText(e)));
}

/** A feed chip's menu (desktop right-click, Android long-press): Open feed where a click would open it, and Copy
 *  mention: the feed's mention as you would write it, or the text as written while it isn't known. */
export function feedChipMenu(chip: HTMLElement, onOpenFeed: ((key: string) => void) | undefined, android: boolean, toast: (text: string) => void, open = true): MenuEntry[] {
  const copy = copyMentionEntry(chip.dataset.fown || chip.dataset.oref || "");
  if (!open) return [copy];
  const can = !!chip.dataset.fhub;
  return [{ label: "Open feed", icon: "forum", disabled: !can, title: can ? undefined : chip.title || undefined, run: () => openFeedChip(chip, onOpenFeed, android, toast) }, copy];
}
