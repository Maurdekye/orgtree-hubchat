// Mounted Composer + CtxMenu exports for tools/proof-take-photo.mjs (isolated JSDOM proof).
export { act, createElement } from "react";
export { createRoot } from "react-dom/client";
export { api } from "../src/api";
export * as native from "../src/lib/native";
export * as store from "../src/lib/store";
export * as webFiles from "../src/web/files";
export { Composer } from "../src/components/Composer";
export { CtxMenu } from "../src/components/CtxMenu";
export { OsCtx, PlatformCtx, WebCtx } from "../src/components/ui";
export { closeMenu } from "../src/lib/ctxmenu";
