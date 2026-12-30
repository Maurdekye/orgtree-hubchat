// "Open in Orgtree" for invite files (docs/orgtree-invites.md): this computer's Orgtree is started with a copy of the file
// (src-tauri/src/orgtree_invites.rs) and its own window explains the invite and asks. Hubchat never connects or uses the code.
import { api, isWeb, type Attachment, type Message, type OrgtreeOpens } from "../api";
import { inviteCard, isInvite } from "./inviteCard";
import { inviteReader } from "./inviteRead";
import { NewerInviteError } from "./inviteFile";
import { localOrgtreeNow, recheckOrgtree } from "./localOrgtree";
import { errText, openLink } from "./native";
import { isOrgtreeInviteName, parseOrgtreeInvite, RenamedInviteError, type OrgtreeInvite } from "./orgtreeInvite";
import { toast } from "./toast";

export const orgtreeInviteCard = inviteReader<OrgtreeInvite>(isOrgtreeInviteName, parseOrgtreeInvite,
  (e) => (e instanceof NewerInviteError || e instanceof RenamedInviteError ? e.message : "Not a valid invite file"));
export const isOrgtreeInvite = orgtreeInviteCard.is;

export const ELSEWHERE = "Open this on a computer with Orgtree";
/** Why this device can't open the new invites, or null. Not known yet counts as able: opening then tells. */
export function cannotOpen(opens: OrgtreeOpens | null, elsewhere: boolean): string | null {
  if (elsewhere) return ELSEWHERE;
  if (!opens || opens.orgtree) return null;
  if (opens.installed) return "Update Orgtree to open this invite. It needs 4.20.0 or later";
  return opens.unseen ? "Couldn't find Orgtree. If you have it, open it once" : "Orgtree isn't installed on this computer";
}

export const getOrgtree = () => { recheckOrgtree(); return openLink("https://github.com/Maurdekye/orgtree/releases/latest"); };

/** Hand the file to Orgtree. Of either kind; one that is no invite says why. */
export async function openInOrgtree(m: Message, a: Attachment): Promise<void> {
  try {
    const got = await (isInvite(a) ? inviteCard.read(m, a) : orgtreeInviteCard.read(m, a));
    if (got.st === "bad") toast(got.why);
    else if (got.st === "ok") {
      await api.openInviteInOrgtree(a.name, new TextDecoder().decode(got.bytes));
      toast("Opening in Orgtree…");
    }
  } catch (e) {
    recheckOrgtree();
    toast(errText(e));
  }
}

/** Whether the file's menu has "Open in Orgtree": only for an invite, where an Orgtree that takes it is known. */
export function canOpenInOrgtree(m: Message, a: Attachment, platform: "desktop" | "android"): boolean {
  if (platform !== "desktop" || isWeb) return false;
  const opens = localOrgtreeNow().invites;
  if (isInvite(a)) return !!opens?.hub && inviteCard.got(m, a)?.st !== "bad";
  return isOrgtreeInvite(a) && !!opens?.orgtree && orgtreeInviteCard.got(m, a)?.st !== "bad";
}
