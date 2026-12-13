// Shared card for Android 17 (API 37+) Local Network Protection denials.
// Reuses `.probe-card.bad` and `.acts` for symmetry across HubAdder,
// SetupFlow, HubReview, and JoinLink.
import type { ReactNode } from "react";
import { Icon } from "../lib/icons";
import type { LocalNetworkBlockedState } from "../lib/localNetwork";

export function LocalNetworkCard({
  state,
  onAllow,
  onOpenSettings,
  onRetry,
  extra,
  busy,
}: {
  state: LocalNetworkBlockedState;
  onAllow: () => void;
  onOpenSettings: () => void;
  onRetry: () => void;
  extra?: ReactNode;
  busy?: boolean;
}) {
  if (state === "can_ask") {
    return (
      <div className="probe-card bad" data-local-network="can_ask">
        <Icon name="error" />
        <div>
          <b>Local network access needed</b>
          Android 17 requires permission to reach hubs on your local Wi-Fi network. Allow <b>Nearby devices</b> so Hubchat can connect to this hub.
          <div className="acts">
            <button className="btn primary" onClick={onAllow} disabled={busy}>Allow local network</button>
            <button className="btn" onClick={onRetry} disabled={busy}><Icon name="refresh" />Try again</button>
            {extra}
          </div>
        </div>
      </div>
    );
  }
  return (
    <div className="probe-card bad" data-local-network="denied_permanently">
      <Icon name="error" />
      <div>
        <b>Local network access is off</b>
        Hubchat cannot reach hubs on your local Wi-Fi network while Nearby devices is turned off. Open <b>Settings › Apps › Hubchat › Permissions › Nearby devices</b> and allow it, then come back here.
        <div className="acts">
          <button className="btn primary" onClick={onOpenSettings} disabled={busy}>Open app settings</button>
          <button className="btn" onClick={onRetry} disabled={busy}><Icon name="refresh" />Try again</button>
          {extra}
        </div>
      </div>
    </div>
  );
}
