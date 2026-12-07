// Loaded only by the contained scratch proof (tools/proof-cancel-send.mjs) after it installs its DOM.
import { useToasts } from "../src/lib/toast";
export { api } from "../src/api";
export { Conversation } from "../src/components/Conversation";
export { ChatRows } from "../src/components/ChatList";
export { MessageView } from "../src/components/MessageView";
export { CtxMenu } from "../src/components/CtxMenu";
export { closeMenu } from "../src/lib/ctxmenu";
export { OsCtx, PlatformCtx, WebCtx } from "../src/components/ui";
export * as answers from "../src/lib/answers";
export * as cancelsend from "../src/lib/cancelsend";
export * as store from "../src/lib/store";
export { act, createElement } from "react";
export { createRoot } from "react-dom/client";

const seenToastIds = new Set<number>();
const toastLog: string[] = [];

/** Every toast emitted since the last `clearToastLog()` (immune to the 3-item UI cap and 2.6 s auto-dismiss). */
export function toastHistory(): string[] {
  return toastLog.slice();
}
export function clearToastLog(): void {
  toastLog.length = 0;
}

/** The toasts on screen, as text, for the proof to read. */
export function ToastProbe() {
  const list = useToasts();
  for (const t of list) {
    if (!seenToastIds.has(t.id)) {
      seenToastIds.add(t.id);
      toastLog.push(t.text);
    }
  }
  return <div id="toasts">{list.map((t) => t.text).join("|")}</div>;
}
