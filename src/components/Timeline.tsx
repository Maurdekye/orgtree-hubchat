// Parts every scrolling timeline of Hubchat shares: a chat's or a thread's (Conversation.tsx) and a feed's
// (FeedView.tsx). The timeline's scrollTop stays the follow-bottom module's alone (lib/followbottom.ts,
// docs/follow-bottom.md): nothing here writes it.
import { useLayoutEffect, type ReactNode, type RefObject } from "react";
import { Icon, type IconName } from "../lib/icons";
import { dayLabel } from "../lib/format";

/** A count as a badge shows it: at most "99+". */
export const capCount = (n: number): string => (n > 99 ? "99+" : String(n));

/** Measuring a multiline draft briefly shrinks the textarea to one line. Android keyboard insets can also change
 *  twice before paint. A temporarily taller timeline clamps scrollTop upward, which looks like a reader scrolling
 *  up once the timeline shrinks again. So `.tl-wrap` flexes freely and the scroller (`tl`) gets only the observed
 *  heights, before paint; the feed looks for a pending move of the reader's before a larger view can clamp it, and
 *  measures again right after (docs/follow-bottom.md, "Composer resizing"). */
export function useTimelineFit(tl: RefObject<HTMLElement | null>, platform: string, feedChanged: () => void) {
  useLayoutEffect(() => {
    const el = tl.current, wrap = el?.parentElement;
    if (!el || !wrap || typeof ResizeObserver === "undefined") return;
    // Mobile uses a flex child. Desktop positions the same scroller absolutely.
    const prop = platform === "android" ? "flex" : "height";
    const prior = el.style[prop];
    const fit = (h: number) => { el.style[prop] = (prop === "flex" ? "0 0 " : "") + h + "px"; };
    let height = wrap.getBoundingClientRect().height;
    fit(height);
    const observer = new ResizeObserver(([entry]) => {
      const next = entry.contentRect.height;
      if (next === height) return;
      feedChanged(); // see any pending reader movement before a larger view can clamp it
      height = next;
      fit(height);
      feedChanged();
    });
    observer.observe(wrap);
    return () => { observer.disconnect(); el.style[prop] = prior; };
  }, [tl, platform, feedChanged]);
}

/** The round jump control floating over a timeline (`.jump`): hidden (`.hide`) unless `show`, with a count badge
 *  when `count` is above 0. `label` is its whole accessible name; `badge` names the data attribute that carries the
 *  exact count. `up`: the mirrored control at the top of a feed (`.jump.up`). */
export function JumpButton({ show, count, title, label, icon, badge, up, onClick }: {
  show: boolean; count: number; title: string; label: string; icon: IconName; badge: string; up?: boolean; onClick: () => void;
}) {
  return (
    <button className={"jump" + (up ? " up" : "") + (show ? "" : " hide")} onClick={onClick} title={title} aria-label={label}>
      <Icon name={icon} />{count ? <span className="badge" {...{ [badge]: count }}>{capCount(count)}</span> : null}
    </button>
  );
}

/** The day divider between rows of different days. */
export function DayRow({ t }: { t: number }) {
  return <div className="day"><span>{dayLabel(t)}</span></div>;
}

/** The accent line over the first row a reader hasn't seen ("N new messages" in a chat). */
export function NewMark({ children }: { children: ReactNode }) {
  return <div className="newmark">{children}</div>;
}
