// The Directory's one line about hubs that aren't connected (user 2026-12-22 09:02:57Z: a card per hub was "too
// large"). It names them all, the ones that lost their connection first; pressing it says what that means for the list.
import { useId, useState } from "react";
import type { HubStatus } from "../api";
import { Icon } from "../lib/icons";
import { HubHelpLink } from "./HubHelp";

const names = (l: HubStatus[]) => l.map((h) => h.name).join(", ");

export function HubsAway({ hubs }: { hubs: HubStatus[] }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const off = hubs.filter((h) => h.state === "disabled");
  const lost = hubs.filter((h) => h.state !== "connected" && h.state !== "disabled");
  const n = off.length + lost.length;
  if (!n) return null;
  return (
    <div className={"hubs-away" + (lost.length ? " warn" : "")}>
      <button type="button" className="ha-line" onClick={() => setOpen(!open)} aria-expanded={open} aria-controls={id}>
        <Icon name="cloud_off" />
        <span className="ha-t">
          {lost.length ? <span><b>Not connected:</b> {names(lost)}</span> : null}
          {lost.length && off.length ? " · " : null}
          {off.length ? <span><b>Off:</b> {names(off)}</span> : null}
        </span>
        <Icon name={open ? "expand_less" : "expand_more"} />
      </button>
      <div id={id} className="ha-more" hidden={!open}>
        {lost.length ? <p>Hubchat isn't connected to {names(lost)} right now. <HubHelpLink /></p> : null}
        {off.length ? <p>You turned off {names(off)} on this device, in Settings › Hubs.</p> : null}
        <p>{n > 1 ? "Their" : "Its"} part of the list may be out of date, and the status of anyone who is only {n > 1 ? "on these hubs" : "there"} isn't known.</p>
      </div>
    </div>
  );
}
