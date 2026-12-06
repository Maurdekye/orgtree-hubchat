// Loaded only by tools/proof-reactions.mjs after it installs its synthetic DOM.
import { useToasts } from "../src/lib/toast";
export { api } from "../src/api";
export { Conversation } from "../src/components/Conversation";
export { MessageView } from "../src/components/MessageView";
export { MessageInfoBody } from "../src/components/MessageInfo";
export { SettingsSection } from "../src/components/Settings";
export { CtxMenu } from "../src/components/CtxMenu";
export { closeMenu } from "../src/lib/ctxmenu";
export { OsCtx, PlatformCtx, WebCtx } from "../src/components/ui";
export * as store from "../src/lib/store";
export { act, createElement } from "react";
export { createRoot } from "react-dom/client";

export function ToastProbe() {
  const list = useToasts();
  return <div id="toasts">{list.map((t) => t.text).join("|")}</div>;
}
