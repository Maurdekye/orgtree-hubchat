// The card of an invite to another computer's Orgtree in a chat, thread or feed (docs/orgtree-invites.md): whose Orgtree,
// what it gives and until when. A click hands the file to this computer's Orgtree. Like the mail hub invite's card, a file
// that isn't a readable invite, and one still being sent, keeps the file card.
import type { ReactNode } from "react";
import { isWeb, type Attachment, type Message } from "../api";
import { attDownload } from "../lib/attops";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { errText } from "../lib/native";
import { orgtreeInviteWords } from "../lib/orgtreeInvite";
import { cannotOpen, ELSEWHERE, getOrgtree, openInOrgtree, orgtreeInviteCard } from "../lib/orgtreeInviteCard";
import { useHubs } from "../lib/store";
import { toast } from "../lib/toast";
import { InviteFrame, useInviteFile } from "./InviteCard";
import { useNow, usePlatform, useWeb } from "./ui";

export function OrgtreeInviteCard({ a, m, fallback }: { a: Attachment; m: Message; fallback: (note?: string) => ReactNode }) {
  const web = useWeb(), android = usePlatform() === "android", elsewhere = web || android;
  const read = orgtreeInviteCard.use(m, a, useHubs());
  const { invites } = useLocalOrgtree(!elsewhere);
  const now = useNow(read.st === "ok", 30_000), file = useInviteFile(a, m);
  if (file.sending) return <>{fallback()}</>;
  if (read.st === "bad") return <>{fallback(read.why)}</>;
  const frame = { a, m, file, kind: "Orgtree invite" };
  if (read.st !== "ok") {
    const says = read.st === "loading" ? "Loading…" : `Couldn't load this invite. ${android ? "Tap" : "Click"} to try again`;
    return <InviteFrame {...frame} icon="key" label={`Orgtree invite ${a.name}. ${says}`} open={() => void orgtreeInviteCard.read(m, a).catch(() => {})}><span className="att-n">{a.name}</span><span className="att-s">{says}</span></InviteFrame>;
  }
  const f = read.file, w = orgtreeInviteWords(f, now), full = f.access === "full", not = cannotOpen(invites, elsewhere);
  const act = (name: string, run: () => Promise<unknown>) => <button className="link" onClick={(e) => { e.stopPropagation(); run().catch((err) => toast(errText(err))); }}>{name}</button>;
  const label = [(not ? "Invite to " : "Open in Orgtree: invite to ") + f.install, w.access, w.gives, w.until, f.note, not].filter(Boolean).join(". ");
  return (
    <InviteFrame {...frame} icon={full ? "warning" : "key"} cls={full ? "full" : undefined} label={label} open={not ? undefined : () => void openInOrgtree(m, a)}>
      <span className="att-n"><bdi>{f.install}</bdi></span>
      <span className={"inv-access " + f.access}>{w.access}</span>
      <span className="inv-line"><bdi>{w.gives}</bdi></span>
      {f.note ? <span className="att-s inv-note"><bdi>{f.note}</bdi></span> : null}
      <span className={"att-s" + (w.late ? " inv-late" : "")}>{w.until}</span>
      {not ? <span className="inv-not">
        <span className="att-s">{not}</span>
        <span className="inv-acts">
          {not === ELSEWHERE ? null : act("Get Orgtree", getOrgtree)}
          {file.moving ? null : act("Download", () => (isWeb ? orgtreeInviteCard.save(m, a) : attDownload(m, a)))}
        </span>
      </span> : null}
    </InviteFrame>
  );
}
