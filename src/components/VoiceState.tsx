// The line under a voice note's player (user 2026-12-31: no file card in a voice note): only while a transfer has
// something to say. A failed or stopped one always, and one whose file is gone from the hub; a running one once it takes a moment, so an ordinary voice note
// doesn't jump as it is sent. The words are the file card's (lib/peers.ts attView). Everything else is in the menu.
import { useEffect, useRef, useState } from "react";
import { isWeb, type Attachment, type Message } from "../api";
import { attCancel, attCanRemove, attDownload, attRemove, attRetrySend } from "../lib/attops";
import { Icon } from "../lib/icons";
import { errText } from "../lib/native";
import { attView } from "../lib/peers";
import { isLocalId, useTransfer } from "../lib/store";
import { toast } from "../lib/toast";

const QUICK_MS = 700;

export function VoiceState({ a, m }: { a: Attachment; m: Message }) {
  const prog = useTransfer(a.local_id);
  const v = attView(a, m, prog && (a.state === "uploading" || a.state === "downloading") ? prog : undefined);
  const busy = v.st === "busy";
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!busy) { setSlow(false); return; }
    const t = setTimeout(() => setSlow(true), QUICK_MS);
    return () => clearTimeout(t);
  }, [busy]);
  // nothing in the bubble tells of a finished download, so it is said once (a browser says it itself)
  const saved = a.download?.state === "done", before = useRef(saved);
  useEffect(() => {
    if (saved && !before.current && !isWeb) toast("Voice note saved");
    before.current = saved;
  }, [saved]);
  // (expired: a download that found the file gone; one known to be gone has its card, lib/media.ts playable)
  if (v.st !== "bad" && v.st !== "expired" && !(busy && slow)) return null;
  const run = (p: Promise<void>) => void p.catch((e) => toast(errText(e)));
  const upload = m.outgoing && !a.download;
  return (
    <div className={"voice-state " + v.st}>
      <span className="voice-state-t" title={v.sub}>{v.sub}</span>
      {v.retry ? <button className="link" onClick={() => run(v.retry === "send" ? attRetrySend(m) : attDownload(m, a))}>Retry</button> : null}
      {upload && m.state === "failed" && !isLocalId(m.id) && attCanRemove(m) ? <button className="link" onClick={() => run(attRemove(m, a))}>Remove file</button> : null}
      {v.cancel ? <button className="att-x" title={upload ? "Cancel upload" : "Cancel download"} onClick={() => run(attCancel(m, a))}><Icon name="close" /></button> : null}
      {v.bar != null ? <span className="att-bar"><i style={{ width: v.bar + "%" }} /></span> : null}
    </div>
  );
}
