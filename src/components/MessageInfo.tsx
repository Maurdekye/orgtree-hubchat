// Message info: the receipt ladder with times (outgoing) or what arrived when.
import { api, type Message } from "../api";
import { Icon } from "../lib/icons";
import { dayLabel, ms, timeSec } from "../lib/format";
import { displayName, hubName, isAgent, isOrg, kindBase, kindInfo, kindOf, preview } from "../lib/peers";
import { forwardHead } from "../lib/forward";
import { contactOf } from "../lib/chatkey";
import { onChatChange, useSnap } from "../lib/store";
import { pressKeys, usePlatform } from "./ui";
import { useEffect, useState, type ReactNode } from "react";
import { languageInEnglish, translatedText, untranslatedReason } from "../lib/translation";
import { reactionAttributionRows } from "../lib/reactions";
import { chatFrom, repliesTo } from "../lib/replies";

/** Active reactions on this message: emoji, who reacted, and when. */
function ReactionsInfo({ m, H, when }: { m: Message; H: (p: { t: string }) => ReactNode; when: (s: string | null) => string | null }) {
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
            <span className="react-info-at">{when(r.at) || "—"}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

/** Every message in the chat that replies to `m` (a multi-reply among them), oldest first; read again whenever the
 *  chat changes, so a reply that arrives or is taken back shows at once. Replies come after it, so the chat is read
 *  from `m` on, every page of it (a page is capped: one read missed older replies). */
function useReplies(m: Message): Message[] {
  const [found, setFound] = useState<{ id: string; list: Message[] }>({ id: "", list: [] });
  const [tick, setTick] = useState(0);
  useEffect(() => onChatChange(m.peer, () => setTick((t) => t + 1)), [m.peer]);
  useEffect(() => {
    let live = true;
    chatFrom(m, (o) => api.chat(m.peer, o)).then((r) => { if (live) setFound({ id: m.id, list: repliesTo(m.id, r) }); }, (e) => console.warn("hc_chat", e));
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
              <span className="q-txt" dir="auto">{preview(r).slice(0, 140)}</span>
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

/** `onShowReply`: show a reply to this message in its chat (the Replies list's links). */
export function MessageInfoBody({ m, onShowReply }: { m: Message; onShowReply?: (id: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const hubs = snap.state?.hubs || [];
  // (the message's `peer` is its chat's key: who it is with is the key's contact, lib/chatkey.ts)
  const c = snap.byAddr.get(contactOf(m.peer));
  const org = isOrg(c);
  const agent = isAgent(c);
  const hub = hubName(hubs, m.hub);
  const when = (s: string | null) => { const t = ms(s); return t ? timeSec(t) + " · " + dayLabel(t) : null; };
  const H = ({ t }: { t: string }) => (platform === "android" ? <div className="sec-h">{t}</div> : <h4 aria-level={2}>{t}</h4>);

  if (!m.outgoing) {
    const kv = (k: string, v: string) => <div className="kv" key={k}><span className="k">{k}</span><span className="v">{v}</span></div>;
    return (
      <div className={platform === "android" ? "pad" : "info-sec"}>
        <H t="Received" />
        {kv("Sent", (when(m.sent_at) || "—") + " (their clock)")}
        {kv("Hub has it", when(m.received_at) || "—")}
        {kv("Read", when(m.read_at) || (m.seen ? "Yes (the time wasn't kept)" : "Not read yet"))}
        {kv("Hub", hub || "—")}
        <Forwarded m={m} H={H} />
        {m.translation ? <Translation m={m} kv={kv} H={H} /> : null}
        <RepliesInfo m={m} H={H} when={when} onShow={onShowReply} />
        <ReactionsInfo m={m} H={H} when={when} />
      </div>
    );
  }
  const steps = [
    { label: "Written on this device", at: m.created_at, note: "Your clock" },
    { label: "Sent: hub " + (hub || "") + " has it", at: m.received_at || (m.state === "sent" ? m.sent_at : null), note: "Hub clock: orders the conversation" },
    { label: "Delivered", at: m.delivered_at, note: org ? "In its org mailbox" : agent ? "Delivered to the agent" : "On their device" },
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
        Ticks: <Icon name="schedule" style={{ display: "inline", width: 13, height: 13, verticalAlign: -2 }} /> waiting · <Icon name="check" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> sent · <Icon name="done_all" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> delivered · <span style={{ color: "var(--ok)" }}><Icon name="done_all" style={{ display: "inline", width: 14, height: 14, verticalAlign: -3 }} /> read</span>. Delivered covers both “fetched” and “delivered”.
      </div>
      <Forwarded m={m} H={H} />
      <RepliesInfo m={m} H={H} when={when} onShow={onShowReply} />
      <ReactionsInfo m={m} H={H} when={when} />
    </div>
  );
}
