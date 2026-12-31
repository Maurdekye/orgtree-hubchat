// Shared by chat attachments and Contact info's file list.
import { isWeb, type Attachment, type Message } from "../api";
import { attCancel, attCanRemove, attDownload, attOpen, attPreview, attRemove, attRetrySend } from "./attops";
import type { MenuEntry } from "./ctxmenu";
import { closeImage, copyImage, openImage, previewable, PREVIEW_MAX } from "./images";
import { inviteAction, inviteCard, openInvite } from "./inviteCard";
import { canOpenInOrgtree, isOrgtreeInvite, openInOrgtree, orgtreeInviteCard } from "./orgtreeInviteCard";
import { openSketch, sketchAction } from "./sketchOpen";
import { isVoiceNote } from "./media";
import { errText, saveBytesOnWeb } from "./native";
import { attView } from "./peers";
import { toast } from "./toast";

export const localAttachment = (m: Message, a: Attachment) =>
  !!(a.local_path && attView(a, m).open) || !!(m.outgoing && a.source && !a.download && attView(a, m).st === "local");

/** Hubchat Web: a voice note saved in one step. An ordinary file is first kept in the browser, and its card then offers it;
 *  a voice note has no card, but its bytes are here for the player. */
async function saveVoiceNote(m: Message, a: Attachment): Promise<void> {
  if (!(await saveBytesOnWeb(await attPreview(m, a), a.name))) throw "The browser didn't save it. Choose Download again.";
}

/** The same file operations the chat card/viewer offers, using native bound
 *  message/attachment IDs (also resolves Android retained content URIs). */
export function attachmentMenu(m: Message, a: Attachment, platform: "desktop" | "android", viewing = false): MenuEntry[] {
  const v = attView(a, m), out: MenuEntry[] = [];
  const run = (p: Promise<unknown>) => void p.catch(e => toast(errText(e)));
  // the zoomed viewer (`viewing`) offers the same actions, less the View it already is (user 2026-11-25 mee317e7dbd9a)
  if (previewable(a) && v.st !== "expired") {
    if (!viewing) out.push({ label: "View", icon: "image", run: () => openImage(m, a) });
    out.push({ label: "Copy image", icon: "copy", run: () => void copyImage(m, a) });
    // sketches (docs/sketches.md): only while the chat's message box can take one; a picture carrying a sketch offers
    // Edit sketch, any other Sketch on it, never both (user 2026-12-06 m1911c31de362)
    const act = sketchAction(m, a);
    if (act) {
      // from the zoomed viewer, the viewer closes first (on Android its history entry comes off before the sheet's)
      const leave = viewing ? { close: () => { if (platform === "android") history.back(); else closeImage(); }, android: platform === "android" } : undefined;
      out.push({ label: act === "edit" ? "Edit sketch" : "Sketch on it", icon: "edit", run: () => void openSketch(m, a, leave) });
    }
  }
  // a mail hub invite: its card's click, then the file's own actions (user 2026-12-28)
  const invite = inviteAction(m, a);
  if (invite) out.push({ label: invite, icon: "dns", run: () => void openInvite(m, a) });
  if (canOpenInOrgtree(m, a, platform)) out.push({ label: "Open in Orgtree", icon: "open_in_new", run: () => void openInOrgtree(m, a) });
  const card = invite ? inviteCard : isOrgtreeInvite(a) ? orgtreeInviteCard : null;
  const voice = isWeb && isVoiceNote(a.name) && a.bytes <= PREVIEW_MAX;
  const download = () => run(card && isWeb ? card.save(m, a) : voice ? saveVoiceNote(m, a) : attDownload(m, a));
  if (v.download) out.push({ label: "Download", icon: "download", run: download });
  if (v.retry === "download") out.push({ label: "Retry download", icon: "refresh", run: download });
  if (v.retry === "send") out.push({ label: "Retry upload", icon: "refresh", run: () => run(attRetrySend(m)) });
  if (localAttachment(m, a)) {
    out.push({ label: "Open", icon: "open_in_new", run: () => run(attOpen(m, a, false)) });
    if (platform === "desktop" && !isWeb) out.push({ label: "Show in folder", icon: "folder", run: () => run(attOpen(m, a, true)) });
  }
  if (v.cancel) out.push({ label: m.outgoing && !a.download ? "Cancel upload" : "Cancel download", icon: "close", run: () => run(attCancel(m, a)) });
  if (m.outgoing && m.state === "failed" && !a.download && attCanRemove(m)) out.push({ label: "Remove file", icon: "close", run: () => run(attRemove(m, a)) });
  return out;
}
