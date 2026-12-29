// Message info: the receipt ladder with times (outgoing) or what arrived when.
import { api, type Message } from "../api";
import { Icon } from "../lib/icons";
import { dayLabel, ms, timeSec } from "../lib/format";
import { displayName, isAgent, isOrg, kindBase, kindInfo, kindOf, preview } from "../lib/peers";
import {
  DELIVERY_EXPLAIN_NOTE,
  deliveredStepNote,
  deliverySectionState,
  outcomeLabel,
  resolveMessageDelivery,
  sentStepView,
  verificationLabel,
  type ResolvedMessageDelivery,
  DELIVERY_WAITING_NOTE,
  OWN_SHORT_NOTE,
  SHORT_NOTE,
  UNREADABLE_NOTE,
  WAITING_FOR_HUB,
} from "../lib/messageInfo";
import { forwardHead } from "../lib/forward";
import { contactOf } from "../lib/chatkey";
import { onChatChange, useFeedTimeline, useSnap } from "../lib/store";
import { pressKeys, usePlatform } from "./ui";
import { MessageView } from "./MessageView";
import { postMessage } from "../lib/feedpost";
import { feedTitle } from "../lib/feedview";
import { hubName } from "../lib/peers";
import { useEffect, useState, type ReactNode } from "react";
import { languageInEnglish, translatedText, untranslatedReason } from "../lib/translation";
import { reactionAttributionRows } from "../lib/reactions";

/** Active reactions on this message: emoji, who reacted, and when. */
function ReactionsInfo({ m, H, when }: { m: Message; H: (p: { t: string }) => ReactNode; /** absent: a feed's hub tells no times */ when?: (s: string | null) => string | null }) {
  const snap = useSnap();
  const platform = usePlatform();
  const rows = reactionAttributionRows(m.reactions, snap.byAddr, snap.state?.me?.address);
  if (!rows.length) return null;
  return (
    <div data-reactions-info="1">
      <H t="Reactions" />
      <div className={"react-info-list" + (platform === "android" ? " pad" : "")}>
        {rows.map((r) => (
          <div className="react-info-row" key={r.by + ":" + r.emoji}>
            <span className="react-info-em">{r.emoji}</span>
            <div className="react-info-who">
              <div className="react-info-name">{r.name}</div>
              {!r.isMe ? <div className="react-info-addr mono">@net:{r.by}</div> : null}
            </div>
            {when ? <span className="react-info-at">{when(r.at) || "—"}</span> : null}
          </div>
        ))}
      </div>
    </div>
  );
}

/** Every message in the chat that replies to `m` (a multi-reply among them), oldest first; read again whenever the
 *  chat changes, so a reply that arrives or is taken back shows at once. The core finds them by the stored link
 *  (hc_replies), not by time: a multi-reply is kept after its first message only, so it may sit before `m`. */
function useReplies(m: Message): Message[] {
  const [found, setFound] = useState<{ id: string; list: Message[] }>({ id: "", list: [] });
  const [tick, setTick] = useState(0);
  useEffect(() => onChatChange(m.peer, () => setTick((t) => t + 1)), [m.peer]);
  useEffect(() => {
    let live = true;
    api.replies(m.peer, m.id).then((r) => { if (live) setFound({ id: m.id, list: r }); }, (e) => console.warn("hc_chat", e));
    return () => { live = false; };
    // m changes identity on every read of it: its id and chat are what matter
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [m.id, m.peer, tick]);
  return found.id === m.id ? found.list : [];
}

/** The messages that reply to this one, each a reply quote (the same look and jump as a reply's own quote, user
 *  2026-12-11): a click shows that reply in its chat, highlighted. Nothing when nobody replied. */
function RepliesInfo({ m, H, when, onShow }: { m: Message; H: (p: { t: string }) => ReactNode; when: (s: string | null) => string | null; onShow?: (id: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const replies = useReplies(m);
  if (!replies.length) return null;
  const c = snap.byAddr.get(contactOf(m.peer));
  const kind = kindOf(c);
  const name = displayName(c, contactOf(m.peer));
  return (
    <div data-replies-info="1">
      <H t="Replies" />
      <div className={"reply-info-list" + (platform === "android" ? " pad" : "")}>
        {replies.map((r) => {
          const kc = r.outgoing ? "k-me" : kindBase(kind) === "person" ? "" : kindInfo(kind).cls;
          const show = () => onShow?.(r.id);
          return (
            <div className={"quote " + kc} key={r.id} onClick={show} title="Show this reply" role="button" tabIndex={0} onKeyDown={pressKeys(show)}>
              <span className="q-who">{r.outgoing ? "You" : name}<span className="q-at">{when(r.created_at) ?? ""}</span></span>
              <span className="q-txt" dir="auto">{preview(r, snap.feeds).slice(0, 140)}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** A message's translation for us (Mail hub 2.4.0): both versions, or why there is none. */
function Translation({ m, kv, H }: { m: Message; kv: (k: string, v: string) => ReactNode; H: (p: { t: string }) => ReactNode }) {
  const t = m.translation!;
  const text = translatedText(m);
  const into = languageInEnglish(t.lang);
  return (
    <>
      <H t="Translation" />
      {text !== null
        ? <>
            {kv("Translated", (t.source_lang ? "From " + languageInEnglish(t.source_lang) + " into " : "Into ") + into + ", by your hub")}
            <div className="kv"><span className="k">Original</span><span className="v" dir="auto" style={{ whiteSpace: "pre-wrap" }}>{m.body}</span></div>
            <div className="kv"><span className="k">Translation</span><span className="v" dir="auto" style={{ whiteSpace: "pre-wrap" }}>{text}</span></div>
          </>
        : kv("Translated", untranslatedReason(m) ?? (t.status === "pending" ? "Into " + into + ": waiting for your hub" : "No"))}
    </>
  );
}

/** A forwarded message: who wrote the original and when, as far as this device can tell. Whoever forwarded it
 *  states both; the hub does not check them, and a received one says so. */
function Forwarded({ m, H }: { m: Message; H: (p: { t: string }) => ReactNode }) {
  const snap = useSnap();
  const h = forwardHead(m, snap.state?.me?.address);
  if (!h) return null;
  const t = ms(m.forward?.at ?? null);
  const who = h.who === "contact" ? displayName(snap.byAddr.get(h.address), h.address) + " (@net:" + h.address + ")"
    : h.who === "you" ? "You"
    : m.forward?.from ? (m.outgoing ? "You" : displayName(snap.byAddr.get(contactOf(m.peer)), contactOf(m.peer)) + ", who forwarded it")
    : "Not someone on your hubs, or not said";
  return (
    <div data-forward-info={h.who}>
      <H t="Forwarded" />
      <div className="kv"><span className="k">Written by</span><span className="v">{who}</span></div>
      <div className="kv"><span className="k">Written</span><span className="v">{t ? timeSec(t) + " · " + dayLabel(t) : "—"}</span></div>
      {m.outgoing ? null : <div className="kv"><span className="k">Checked</span><span className="v">No: as stated by the sender</span></div>}
    </div>
  );
}

/** Shared "Sent through" route list for both incoming and outgoing Message Info. */
function SentThrough({
  m,
  delivery,
  H,
  when,
  padded,
}: {
  m: Message;
  delivery: ResolvedMessageDelivery;
  H: (p: { t: string }) => ReactNode;
  when: (s: string | null) => string | null;
  padded: boolean;
}) {
  const platform = usePlatform();
  const padCls = platform === "android" && !padded ? " pad" : "";
  const section = deliverySectionState(m, delivery);
  return (
    <div
      data-delivery-routes="1"
      data-delivery-complete={delivery.complete ? "1" : "0"}
      data-delivery-legacy={delivery.legacy ? "1" : "0"}
    >
      <H t="Sent through" />
      <div className={"route-info-list" + padCls}>
        {delivery.routes.length === 0 ? (
          <div className="route-info-empty" data-delivery-empty="1">{section.emptyText}</div>
        ) : (
          delivery.routes.map((r) => {
            const ver = verificationLabel(r.verification);
            const out = r.outcome ? outcomeLabel(r.outcome) : null;
            const showHistorical = r.historical && !out;
            const at = when(r.acceptedAt);
            return (
              <div className="route-info-row" key={r.key} data-delivery-route={r.key}>
                <Icon name="dns" className="route-info-ic" />
                <div className="route-info-main">
                  <div className="route-info-head">
                    <span className="route-info-name">{r.name}</span>
                    {r.shortName ? <span className="route-info-id mono">{r.shortName}</span> : null}
                    {r.shortId ? <span className="route-info-id mono">{r.shortId}</span> : null}
                  </div>
                  {ver || out || showHistorical ? (
                    <div className="route-info-meta">
                      {ver ? (
                        <span className={"route-badge " + ver.tone} data-route-verification={r.verification}>
                          {ver.text}
                        </span>
                      ) : null}
                      {out ? (
                        <span className={"route-badge " + out.tone} data-route-outcome={r.outcome!}>
                          {out.text}
                        </span>
                      ) : null}
                      {out?.detail ? <span className="route-info-note">{out.detail}</span> : null}
                      {showHistorical ? (
                        <span className="route-badge dim" data-route-historical="1">
                          Removed from this device
                        </span>
                      ) : null}
                    </div>
                  ) : null}
                </div>
                <span className="route-info-at">{at || "—"}</span>
              </div>
            );
          })
        )}
        {delivery.waiting.map((name, i) => (
          <div className="route-info-row" key={"waiting:" + i} data-delivery-waiting="1">
            <Icon name="dns" className="route-info-ic" />
            <div className="route-info-main">
              <div className="route-info-head"><span className="route-info-name">{name}</span></div>
              <div className="route-info-meta"><span className="route-badge dim">{WAITING_FOR_HUB}</span></div>
            </div>
            <span className="route-info-at">—</span>
          </div>
        ))}
        {delivery.short ? <div className="route-info-incomplete" data-delivery-short="1">{delivery.unreadable ? UNREADABLE_NOTE : SHORT_NOTE}</div> : null}
        {delivery.ownShort ? <div className="route-info-incomplete" data-delivery-own-short="1">{OWN_SHORT_NOTE}</div> : null}
        {section.incompleteText ? (
          <div className="route-info-incomplete" data-delivery-incomplete="1">
            {section.incompleteText}
          </div>
        ) : null}
        <div className="help route-info-explain" data-delivery-explain="1">
          {delivery.waiting.length ? DELIVERY_WAITING_NOTE : DELIVERY_EXPLAIN_NOTE}
        </div>
      </div>
    </div>
  );
}

/** `onShowReply`: show a reply to this message in its chat (the Replies list's links). */
/** Message info for a feed's post: who wrote it, when, where it is and who reacted. (A feed has no receipts.) */
export function PostInfo({ feedKey, id }: { feedKey: string; id: string }) {
  const snap = useSnap();
  const platform = usePlatform();
  const tl = useFeedTimeline(feedKey);
  const p = tl?.posts.find((x) => x.id === id && !x.removed);
  if (!tl) return null;
  if (!p) return <div className={platform === "android" ? "empty" : "list-empty"}>This post is no longer on this device.</div>;
  const f = snap.feeds.find((x) => x.key === feedKey);
  const m = postMessage(p, f?.hub ?? ""), t = ms(p.at), noop = () => {};
  const H = ({ t }: { t: string }) => (platform === "android" ? <div className="sec-h">{t}</div> : <h4 aria-level={2}>{t}</h4>);
  const kv = (k: string, v: ReactNode) => <div className="kv" key={k}><span className="k">{k}</span><span className="v">{v}</span></div>;
  return (
    <>
      <div className={platform === "android" ? undefined : "mi-preview"} style={platform === "android" ? { padding: "14px 12px 4px" } : undefined}>
        <MessageView m={m} first peerName={displayName(snap.byAddr.get(p.from), p.from)} peerKind={kindOf(snap.byAddr.get(p.from))} quoted={undefined} hover={false} mentionOpen={false} onReply={noop} onDelete={noop} onJump={noop} onOpenAddr={noop} />
      </div>
      <div className={"post-info " + (platform === "android" ? "pad mi-rows" : "info-sec")}>
        <H t="Post" />
        {kv("From", p.outgoing ? "You" : displayName(snap.byAddr.get(p.from), p.from))}
        {kv("Address", <span className="mono">@net:{p.from}</span>)}
        {kv("Posted", t ? timeSec(t) + " · " + dayLabel(t) : "—")}
        {f ? kv("Feed", feedTitle(f)) : null}
        {f ? kv("Hub", hubName(snap.state?.hubs || [], f.hub)) : null}
        <ReactionsInfo m={m} H={H} />
      </div>
    </>
  );
}

export function MessageInfoBody({ m, onShowReply }: { m: Message; onShowReply?: (id: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const hubs = snap.state?.hubs || [];
  // (the message's `peer` is its chat's key: who it is with is the key's contact, lib/chatkey.ts)
  const c = snap.byAddr.get(contactOf(m.peer));
  const org = isOrg(c);
  const agent = isAgent(c);
  const delivery = resolveMessageDelivery(m, hubs);
  const when = (s: string | null) => { const t = ms(s); return t ? timeSec(t) + " · " + dayLabel(t) : null; };
  const H = ({ t }: { t: string }) => (platform === "android" ? <div className="sec-h">{t}</div> : <h4 aria-level={2}>{t}</h4>);

  if (!m.outgoing) {
    const kv = (k: string, v: string) => <div className="kv" key={k}><span className="k">{k}</span><span className="v">{v}</span></div>;
    return (
      <div className={platform === "android" ? "pad mi-rows" : "info-sec"}>
        <H t="Received" />
        {kv("Sent", (when(m.sent_at) || "—") + " (their clock)")}
        {kv("Hub has it", when(delivery.earliestAcceptedAt || m.received_at) || "—")}
        {kv("Read", when(m.read_at) || (m.seen ? "Yes (the time wasn't kept)" : "Not read yet"))}
        <SentThrough m={m} delivery={delivery} H={H} when={when} padded />
        <Forwarded m={m} H={H} />
        {m.translation ? <Translation m={m} kv={kv} H={H} /> : null}
        <RepliesInfo m={m} H={H} when={when} onShow={onShowReply} />
        <ReactionsInfo m={m} H={H} when={when} />
      </div>
    );
  }
  const sent = sentStepView(m, delivery);
  const steps = [
    { label: "Written on this device", at: m.created_at, note: "Your clock" },
    { label: sent.label, at: sent.at, note: sent.note },
    { label: "Delivered", at: m.delivered_at, note: deliveredStepNote(org, agent) },
    { label: "Read", at: m.read_at, note: agent ? "An agent or a person opened it" : "They opened the chat" },
  ];
  return (
    <div className={platform === "android" ? "" : "info-sec"}>
      <H t="Delivery" />
      {m.state === "failed" ? <div className="failed-line" style={{ margin: platform === "android" ? "0 20px 12px" : "0 0 12px" }}><Icon name="error" /><span>Not sent{m.error ? ": " + m.error : ""}</span></div> : null}
      <ul className="ladder">
        {steps.map((s, i) => {
          const w = when(s.at);
          const done = !!w;
          // the last step, once the hub has it: say it plainly (user 23:51Z)
          const wait = !w && i === steps.length - 1 && !!steps[1].at ? "Not read yet" : "—";
          return (
            <li key={s.label} className={done ? "done" : ""}>
              <span className="ladder-marker">{done ? <Icon name="check" /> : null}</span>
              <div className="ll">{s.label}</div>
              {done ? <div className="lt">{w || "time not recorded"}</div> : <div className="lt dim">{wait}</div>}
              <div className="ln">{s.note}</div>
            </li>
          );
        })}
      </ul>
      <div className={"help" + (platform === "android" ? " pad" : "")} style={{ fontSize: 12 }}>
        Ticks: <Icon name="schedule" style={{ display: "inline", width: 13, height: 13, verticalAlign: -2 }} /> waiting · <Icon name="check" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> sent · <Icon name="done_all" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> delivered · <span style={{ color: "var(--ok)" }}><Icon name="done_all" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> read</span>. Delivered covers both “fetched” and “delivered” at the account level.
      </div>
      <SentThrough m={m} delivery={delivery} H={H} when={when} padded={false} />
      <Forwarded m={m} H={H} />
      <RepliesInfo m={m} H={H} when={when} onShow={onShowReply} />
      <ReactionsInfo m={m} H={H} when={when} />
    </div>
  );
}
