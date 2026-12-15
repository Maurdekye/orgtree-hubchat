// The UI's whole interface to the Rust core (src-tauri/src/commands.rs).
// The core owns hubs, identity, messages and transfers; the UI renders what
// these calls return and re-reads when an `hc` event says something changed.
//
// Outside Tauri (a plain browser during `npm run dev`) boot.tsx installs the
// in-memory mock from src/lib/mock.ts over `api` before the first render, so
// the UI can be developed and screenshotted without the Rust core. Hubchat
// Web (src/web) installs the real core, running in the page's own worker.
import { convertFileSrc, invoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

/** How the commands reach the core: Tauri's IPC in the apps, the core's worker in Hubchat Web (src/web). */
export interface Transport {
  invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T>;
  listen<T>(event: string, handler: (e: { payload: T }) => void): Promise<UnlistenFn>;
  /** Where a player reads `<message>/<attachment>` from; null where there is no player. */
  mediaUrl(path: string): string | null;
}

/** A hub and this browser's notifications: `needs_update` is a hub without Web Push, `refused` one that said no. */
export interface WebPushHub { url: string; name: string; state: "registered" | "needs_update" | "refused" | "waiting" }

export type HubState = "connecting" | "connected" | "refused" | "token_required" | "disconnected" | "disabled";

export interface HubTokenProbe {
  valid: boolean;
  id?: string | null;
  kind?: string | null;
  label?: string | null;
  code?: string | null;
}

export interface RedeemHubInviteResult {
  url: string;
  id: string;
  kind: string;
  label: string;
  token_hint?: string | null;
  saved: boolean;
}

export interface HubInviteLink {
  url: string;
  invite: string;
  name: string | null;
}

export interface PendingInviteFile {
  text?: string | null;
  error?: string | null;
  name?: string | null;
}

export interface AcceptInviteFileResult {
  url: string;
  hub_name: string;
  hub_id?: string | null;
  token_id: string;
  kind: string;
  label: string;
  token_hint?: string | null;
  already_connected: boolean;
  re_enabled: boolean;
}

export interface ProbeInviteFileResult {
  url: string;
  hub_name: string;
  hub_id?: string | null;
  version?: string | null;
  max_attachment_bytes: number;
  secure: boolean;
  features: string[];
  invite_label?: string | null;
  expires_at?: string | null;
}

export interface HubStatus {
  url: string;
  name: string;
  state: HubState;
  error: string | null;
  /** Unix ms of the next reconnect while disconnected. */
  retry_at_ms: number | null;
  max_attachment_bytes: number;
  features: string[];
  /** The hub's software version, as it reports it (absent or null: unknown). */
  version?: string | null;
  /** The hub's clock minus ours, ms (hubs that report it). */
  clock_offset_ms?: number | null;
  /** Whether the hub translates (Mail hub 2.4.0): off, ok, no_key or key_refused; null when it doesn't say. */
  translation?: string | null;
  /** Persisted `hub.reactions.<url>` flag from the last `/healthz` read (allows offline queueing while connecting/disconnected). */
  supports_reactions_cached?: boolean;
  /** Mail hub 2.10.0 (`secure_hubs`): whether this hub currently requires an access token. */
  secure?: boolean;
  /** Whether this device holds a saved token for this hub. */
  has_token?: boolean;
  /** Non-secret suffix hint (`••••xxxx`) when a token is configured. */
  token_hint?: string | null;
  /** Structured `hub_token_*` error code while in `token_required`. */
  token_error?: string | null;
}

/** What one step back through a chat's hub history did (lazy history). */
/** What one Re-fetch did (`refetchChat`). */
export interface Refetched {
  /** Messages new to this device. */
  added: number;
  /** Hubs that couldn't be asked. */
  unreachable: string[];
  /** Hubs whose history was longer than one press walks. */
  more: string[];
}

export interface OlderPage {
  /** Messages new to this device. */
  added: number;
  /** Hubs with still older messages of this chat. */
  more: string[];
  /** Hubs that hold older messages not loaded yet but can't be asked now. */
  unreachable: string[];
}

export interface Me {
  id: string;
  address: string;
  name: string;
  about: string;
  picture?: PictureMeta | null;
}

export interface PictureMeta { picture_owner?: string | null; revision: string; sha256: string | null; width: number; height: number; bytes: number }
export interface PictureRecord extends PictureMeta { data: string | null }
export interface PictureCrop { x: number; y: number; size: number }

/** Settings › Developer: the local diagnostic log (src-tauri/src/trace.rs). */
export interface LogInfo {
  /** The log is running on this device. */
  active: boolean;
  /** Verbose logging is on now. */
  verbose: boolean;
  /** What this build does without a setting (a development build is verbose). */
  default_verbose: boolean;
  /** HUBCHAT_LOG_VERBOSE fixes the switch for this run. */
  pinned: boolean;
  dir: string;
  /** The usual folder could not be written: the log is in a temporary folder. */
  fallback: boolean;
  files: number;
  bytes: number;
  max_bytes: number;
  retention_days: number;
}

/** Android: a newer release this phone can install. */
export interface AppUpdate {
  version: string;
  notes: string;
  url: string;
  signature: string;
}

/** The updater as the tray shows it (src/lib/updates.ts trayView). */
export interface TrayUpdates {
  phase: "idle" | "checking" | "none" | "error" | "installing" | "failed";
  /** The newer version a check found. */
  available: string | null;
  /** Check when Hubchat starts and every 6 hours. */
  auto: boolean;
}

/** What a click in the tray asks the updater for. */
export type TrayAsk = { k: "check" } | { k: "install" } | { k: "auto"; on: boolean };

/** Settings › Notifications. */
export interface NotifySettings {
  /** Notify for chats that aren't on screen. */
  enabled: boolean;
  /** Show the message text (off: "New message"). */
  preview: boolean;
  /** Play a sound (desktop; Android follows its own channel settings). */
  sound: boolean;
  /** Off by default: reactions update silently. On: notify on peer reaction adds. */
  reactions?: boolean;
}

export interface PushState {
  enabled: boolean;
  active: boolean;
  distributor: string;
  distributors: string[];
  status: string;
}

/** Your status (Mail hub 2.3.0 feature `status`): your hubs keep it, so it is the same on all your devices. */
export type MyStatus = "auto" | "online" | "busy" | "dnd" | "invisible";

/** Linux only: where this session keeps the identity key. */
export type KeyStorage = "keyring" | "file";

export interface State {
  me: Me | null;
  recovery_saved: boolean;
  read_receipts: boolean;
  /** Your status, picked on your avatar (on Do not disturb nothing shows or sounds on any of your devices). */
  status: MyStatus;
  /** The language you read in (Settings › Profile; Mail hub 2.4.0 translation), "" for none: the same on all your
   *  devices, and told to no one else. */
  language: string;
  notifications: NotifySettings;
  /** Android (design D6): stay connected (true) or check about every 15 minutes; null on desktop. */
  stay_connected: boolean | null;
  push: PushState | null;
  file_background_hint: string | null;
  /** What other devices see this one called: its own name, or the one set in Settings › Devices. */
  device_name: string;
  /** The phone's maker on Android ("samsung", "Google"); empty elsewhere. */
  device_maker: string;
  hubs: HubStatus[];
  platform: "desktop" | "android";
  /** Host OS (`std::env::consts::OS`, e.g. "windows", "linux", "macos"). Absent from older shells or Hubchat Web. */
  os?: string;
  /** What runs the core: an installed app, or this page (Hubchat Web). `platform` stays the layout; the UI
   *  hides what a web page cannot do by this. Absent from an older shell: an app. */
  shell?: "tauri" | "web";
  /** This device had an identity but its key is gone (the lost-key screen). */
  key_lost: KeyLost | null;
  /** The key was restored from Hubchat's backup (Windows); say so once. */
  key_restored: boolean;
  /** Linux only: where this session keeps the identity key ("keyring" or "file"). */
  key_storage?: KeyStorage | null;
  /** Set when the per-hub token store could not be opened/decoded at startup. */
  tokens_unreadable?: string | null;
}

/** Android 17 (API 37+): runtime state of ACCESS_LOCAL_NETWORK ("not_needed" elsewhere). */
export type LocalNetworkPermission = "not_needed" | "granted" | "can_ask" | "denied_permanently";

/** Why the lost-key screen shows (user 2026-10-10: Windows lost every saved sign-in). */
export interface KeyLost {
  /** Whose data is on this device, when Hubchat noted it. */
  address: string | null;
  /** The key store didn't answer: it may still have the key. */
  unreadable: boolean;
  /** Linux only: the key store in this session holds a different identity. */
  found?: string | null;
  /** Sign out of this device stopped partway: the screen offers to finish it. */
  signing_out?: boolean;
}

/** Outgoing: queued | sending | sent | fetched | delivered | read | failed. Incoming: received. */
export type MessageState =
  | "queued" | "sending" | "sent" | "fetched" | "delivered" | "read" | "failed" | "received";

/** pending | uploading | uploaded | failed | cancelled (outgoing);
 *  remote | downloading | done | failed | cancelled | expired (incoming). */
export interface TransferView {
  local_id: string; message_id: string; created_at: string; peer: string; name: string;
  upload: boolean; state: string; done: number; total: number; error: string | null;
}
export interface TransferPage { rows: TransferView[]; next: string | null }
export interface TransferHistoryView extends Omit<TransferView, "done"> {
  available: boolean;
  can_redownload: boolean;
}
export interface TransferHistoryPage { rows: TransferHistoryView[]; next: string | null }
export interface DownloadStatus {
  restarted?: boolean;
  state: string;
  confirmed: number;
  retry_at: number;
  error: string | null;
}
export interface Attachment {
  upload_confirmed?: number;
  download?: DownloadStatus | null;
  local_id: string;
  hub_id: string | null;
  name: string;
  bytes: number;
  source: string | null;
  local_path: string | null;
  state: string;
  error: string | null;
}

/** One active emoji reaction on a message (Mail hub 2.9.0, feature `reactions`). */
export interface Reaction {
  by: string;
  emoji: string;
  at: string;
}

/** One locally queued reaction waiting to send on a message (e.g. while pinned hub is away or lacks the message). */
export interface PendingReaction {
  emoji: string;
  op: "add" | "remove";
  not_on_pinned_hub?: boolean;
}

export interface Message {
  id: string;
  /** The key of the chat it is in: the contact's address, or `<address>/<thread>` for a message in a thread. */
  peer: string;
  outgoing: boolean;
  hub: string | null;
  /** Every hub currently holding this message (`message_hubs`, sorted by URL). Always present from core (`[]` when no hub holds a retained message); absent only on unsent local placeholders or legacy fixtures. */
  hubs?: string[];
  body: string;
  kind: string | null;
  reply_to: string | null;
  /** A multi-reply: every message it answers, oldest first (reply_to is the
   *  first). Absent for an ordinary or single reply. */
  replies?: string[];
  /** A question card's preset options (kind "question"); absent: free-response. */
  question?: QuestionMeta | null;
  /** The options this message picked on the question cards it answers. */
  answers?: Answer[];
  sent_at: string | null;
  received_at: string | null;
  created_at: string;
  state: MessageState;
  fetched_at: string | null;
  delivered_at: string | null;
  read_at: string | null;
  error: string | null;
  seen: boolean;
  attachments: Attachment[];
  /** Its translation for us, the reader (Mail hub 2.4.0): absent when none was needed. */
  translation?: Translation | null;
  /** A forwarded message's mark (docs/question-cards.md): when the original was written and, only when this
   *  device's address book holds them, who wrote it. Absent on a message that is no forward. */
  forward?: ForwardMark | null;
  /** Active emoji reactions on this message (Mail hub 2.9.0, feature `reactions`). */
  reactions?: Reaction[];
  /** Locally queued reactions waiting to send on this message. */
  pending_reactions?: PendingReaction[];
}

/** What a forward says about its original, as its sender states it (the hub does not check it). */
export interface ForwardMark {
  /** When the original was written (RFC 3339). */
  at?: string;
  /** The original author's address: present only when this device already knows that address. */
  from?: string;
}

/** One file of a message asked about before it is forwarded: here on this device, on a hub only, or gone (the
 *  forward goes without it). */
export interface ForwardFile {
  name: string;
  bytes: number;
  state: "here" | "hub" | "gone";
  /** For "hub": the hub that copies the file itself for a chat it lists, so nothing is downloaded. Without it, or
   *  for a chat on another hub, the file is downloaded first (to a hidden folder, never Downloads). */
  hub?: string;
}

/** What forwarding one message would take, as the core tells it before Send. */
export interface ForwardCheck {
  id: string;
  /** Why it cannot be forwarded at all. */
  refused: string | null;
  /** What goes to the hub: its text and the files that go. */
  bytes: number;
  files: ForwardFile[];
}

/** A message's translation for its reader, as the hub tells it: pending, translated (with its text and source
 *  language), too_long, limit or failed. */
export interface Translation {
  lang: string;
  status: "pending" | "translated" | "too_long" | "limit" | "failed";
  source_lang?: string;
  body?: string;
}

/** A thread (Mail hub 2.7.0, hub feature `threads`): a named side conversation with one contact, merged over the
 *  hubs that hold it. Its messages are the chat `key` (lib/chatkey.ts), with their own summary in `chats`. */
export interface Thread {
  /** Its chat key: `<contact>/<thread>`. */
  key: string;
  contact: string;
  /** Its name: lowercase letters and digits in groups joined by single hyphens. */
  thread: string;
  /** Open on any hub that holds it. A close or reopen picked here shows at once. */
  open: boolean;
  /** The hubs that hold it, by address. */
  hubs: string[];
  /** Which conversation this is, as an opaque word this device keeps while any of our hubs holds the thread (a
   *  hub that joins or leaves does not change it): a thread made later under the same name has another. What a
   *  chat's window saves for a thread (its draft, its picked answers) says it, so a late save is not kept for
   *  the other. */
  of: string;
  /** The other side is active in this thread right now on any hub that holds it (Mail hub 2.8.0, `client_kinds`). */
  active: boolean;
  /** When the other side was last active in this thread (Mail hub 2.8.0, `client_kinds`). */
  active_at: string | null;
  /** The hub that said `active_at`: the time is on its clock (worded against its clock offset). */
  active_hub?: string | null;
  created_by: string | null;
  created_at: string | null;
  state_by: string | null;
  state_at: string | null;
  /** The contact's DM was closed on this device ("Close DM"): none of its chats is listed until mail comes. Apart
   *  from that an open thread shows with its contact, even one nothing was ever written in. */
  closed_dm: boolean;
  /** Active winning thread picture metadata across hubs (Mail hub 2.9.0+, `thread_pictures`). */
  picture?: PictureMeta | null;
}

export interface ChatSummary {
  /** The chat's key: a contact's address (its main conversation), or `<address>/<thread>` (lib/chatkey.ts). */
  peer: string;
  last: Message;
  unread: number;
  /** incoming question cards still unanswered (the taskbar dot's rule) */
  needs_answer: number;
  /** the oldest of them: where a click goes */
  first_question?: string | null;
}

/** A directory row: one address merged across every hub that lists it. */
export interface Contact {
  address: string;
  /** person | agent | agent/org | subtype (<base>/<X>) | custom string ("" if unknown) */
  kind: string;
  org_name: string;
  username: string;
  blurb: string;
  online: boolean;
  /** Online, but no one can answer now (Mail hub 2.3.0): busy on every hub
   *  where they are online. Older cores never say it. */
  busy?: boolean;
  /** On Do not disturb (Mail hub 2.3.0): an org whose outside mail is set to
   *  it, on every hub where it is online; a part of busy. Older cores never
   *  say it. */
  dnd?: boolean;
  last_seen: string | null;
  /** Active now (Mail hub 2.6.0, feature `last_active`): a person with
   *  Hubchat in front, an org with an agent in charge of its org mailbox
   *  mid-turn; on any hub of theirs. Older cores never say it. */
  active?: boolean;
  /** When they were last active (Mail hub 2.6.0): the latest any hub of
   *  theirs says; null when none says. Older cores never say it. */
  active_at?: string | null;
  /** The hub that said `active_at` (its clock). Older cores never say it. */
  active_hub?: string | null;
  hubs: string[];
  picture?: PictureMeta | null;
  /** The language a person reads in (Mail hub 2.4.0), when they chose one. */
  language?: string | null;
  /** We block them (Mail hub 2.6.0, feature `blocking`). Older cores never say it. */
  blocked?: boolean;
  /** They block us (Mail hub 2.6.0). Older cores never say it. */
  blocked_by?: boolean;
  /** In lockdown (Mail hub 2.6.0): `open` when their list counts us, `closed` when not (closed on any hub wins). */
  locked?: "open" | "closed" | null;
}

/** Status of an automatic thread move onto a newly pinned hub. */
export interface ThreadMoveStatus {
  hub: string;
  state: "moving" | "waiting" | "refused";
  error?: string | null;
}

/** Where a chat's messages go (the hub picker, hc_send_route). */
export interface SendRoute {
  /** The hub this contact (its main chat and all its threads) is pinned to; null = Automatic. */
  pinned: string | null;
  /** The hub Automatic would use now (null: none can, it waits). */
  automatic: string | null;
  /** The hub the next message goes through (null: it waits). */
  next: string | null;
  /** My hubs that can carry this chat's messages, by address; `busy`: online there, but busy (Mail hub 2.3.0); `dnd`: on
   *  Do not disturb there (busy too). */
  hubs: { url: string; online: boolean; busy?: boolean; dnd?: boolean }[];
  /** For a thread, all of my hubs whose directory lists the contact (empty/absent for main chats). */
  contact_hubs?: { url: string; online: boolean; busy?: boolean; dnd?: boolean }[];
  /** For a thread pinned to a hub that does not yet hold it: state of the automatic move. */
  thread_move?: ThreadMoveStatus | null;
}

export type Probe =
  /** `discovered`: a bare host, found on one of the hub's known ports (or https). */
  | { result: "connected"; url: string; name: string; max_attachment_bytes: number; features: string[]; version?: string | null; discovered?: boolean; secure?: boolean; hub_id?: string | null; token?: HubTokenProbe | null }
  | { result: "unreachable"; url: string; error: string }
  | { result: "not_a_hub"; url: string; error: string }
  /** Hubchat Web only: something answers at `url`, but does not let this page (`origin`) call it. A hub
   *  does that until its owner adds the page's address to the hub's web app addresses. `error` says so
   *  in a few words, for the places that only show why a hub did not answer. */
  | { result: "not_allowed"; url: string; origin: string; error: string }
  | { result: "invalid"; error: string };

export interface Resolved {
  exact: Contact | null;
  matches: Contact[];
  is_me: boolean;
  valid: boolean;
  address: string;
}

export interface NewAttachment {
  name: string;
  bytes: number;
  /** A path, or on Android a content:// URI from the picker. */
  source: string;
}

export interface NewOutgoing {
  id: string;
  peer: string;
  body: string;
  kind?: string | null;
  /** Preset options when `kind === "question"` (Hubchat 1.8.0 Options attachment); absent/null = free-response question. */
  question?: QuestionMeta | null;
  reply_to?: string | null;
  /** A multi-reply: every message it answers, oldest first (reply_to is the first). */
  replies?: string[];
  /** Options picked on question cards; each card is also in `replies`. */
  answers?: Answer[];
  attachments?: NewAttachment[];
  /** For a thread: the conversation it was written in (`Thread.of`), as the window held it when Send was pressed.
   *  The core queues it only while the thread is still that conversation. */
  of?: string;
}

/** Composer state returned by `hc_cancel_message` ("Unsend") so the message box
 *  is restored exactly as it was before sending. */
export interface UnsentDraft {
  peer: string;
  body: string;
  kind?: string | null;
  question?: QuestionMeta | null;
  reply_to: string | null;
  replies?: string[];
  answers?: Answer[];
  attachments: NewAttachment[];
  missing_attachments?: string[];
}

/** Structured already-read refusal returned by `hc_cancel_message` so every client
 *  (desktop, Android, Web) can suppress the refusal notice when read > 60 s ago. */
export interface CancelAlreadyReadRefusal {
  refused: true;
  reason: "already_read";
  detail: string;
  read_at?: string | null;
  now?: number | string | null;
  silent?: boolean;
}

export type CancelMessageResult = UnsentDraft | CancelAlreadyReadRefusal;

/** A question card's preset options: pick one, or (multiple) one or more. */
export interface QuestionMeta {
  options: string[];
  multiple: boolean;
}

/** The options picked on one question card. */
export interface Answer {
  question: string;
  picked: string[];
}

/** Unsent Options attachment held beside replies and picks (Hubchat 1.8.0). */
export interface DraftQuestion {
  options: string[];
  multiple: boolean;
}

/** A chat's unsent answers (they survive a restart, user 2026-10-11 22:42Z):
 *  the messages the next message replies to, the options picked on
 *  question cards (card id to labels), and any attached Options draft. */
export interface DraftAnswers {
  replies: string[];
  picks: Record<string, string[]>;
  draft_question?: DraftQuestion | null;
}

/** A device using this identity, as a mail hub v2.0 lists it. */
export interface DeviceEntry {
  device_id: string;
  name: string | null;
  created_at: string | null;
  last_seen: string | null;
  online: boolean;
}

export interface Devices {
  this_device: string;
  devices: DeviceEntry[];
}

export type HcEvent =
  | { type: "file_lifecycle" }
  | { type: "chat"; peer: string }
  /** An unread incoming message was removed (e.g. cancelled by its sender). */
  | { type: "unread_removed"; owner: string; peer: string }
  /** A hub connected later filled in older messages of a chat this device
   *  already had, possibly between rows on screen: re-read it in full. */
  | { type: "chat_filled"; peer: string }
  | { type: "incoming"; peer: string; id: string; preview: string }
  | { type: "hub"; url: string }
  | { type: "directory" }
  /** The core has just attached to this window: what it reported before
   *  never arrived here, so everything is read again. */
  | { type: "attached" }
  /** A typing heartbeat from `peer` (hub feature `typing`): it is writing
   *  to us. Shown while the last one came within a second; never a
   *  notification. */
  | { type: "typing"; peer: string }
  /** Your status changed: picked here, or on another of your devices. */
  | { type: "status" }
  /** Your name or about line changed on another of your devices. */
  | { type: "profile" }
  /** The threads changed (Mail hub 2.7.0): one was made, closed, reopened or removed, or what the other side
   *  reports for one moved. Read `threads` again. */
  | { type: "threads" }
  /** A close or reopen picked on this device was not applied: the thread had changed on the hub since. `open` is
   *  the state it has. Said once. */
  | { type: "thread_kept"; peer: string; open: boolean }
  | { type: "reaction"; owner: string; peer: string; message_id: string; of?: string; actor: string; emoji: string; quiet: boolean }
  | { type: "reaction_failed"; peer: string; message_id: string; reason: string }
  | { type: "preparing"; message_id: string; peer: string; name: string; done: number; total: number }
  | { type: "transfer"; local_id: string; message_id: string; upload: boolean; done: number; total: number };

/** What hc_link_start (new device) and hc_link_offer (signed-in device)
 *  return: the one-time code, its QR text and the hub it goes through. */
export interface LinkStart {
  code: string; qr: string;
  /** The hub as this device knows it. */
  hub: string;
  /** What a link offer's QR names it: as other devices may reach it (localhost is no address for a phone). */
  hubs?: string[];
  /** This PC's hub says its relay-only door is off: other devices can't reach it. */
  phone_access_off?: boolean;
}

/** What a typed code, a hubchat://link URL or an older hubchat-link: text holds.
 *  `role`: "give" (a signed-in device offers its identity: the scanner joins),
 *  "take" (a new device asks for one: a signed-in scanner approves), or null
 *  (a typed code; the older hubchat-link: text counts as "take"). */
export type LinkRole = "give" | "take";
export interface ParsedLink {
  code: string;
  /** The likeliest address of the link's hub. */
  hub: string | null;
  /** Every address the link names for its hub, the likeliest first. */
  hubs: string[];
  /** The hub's name, to check the right hub answered. */
  hub_name: string | null;
  role: LinkRole | null;
}

/** One hub an arriving identity brings, as this device reaches it (user 20:38Z). */
export interface HubRow {
  /** The hub as the other device knows it (may be localhost-style). */
  theirs: string;
  /** Best address found on this device: one that answered, else the first candidate. */
  address: string;
  /** Addresses tried, likeliest first. */
  candidates: string[];
  /** The hub name that answered at `address` (null: nothing answered). */
  name: string | null;
  /** Why `address` didn't answer (null when reachable). */
  error: string | null;
  reachable: boolean;
  /** Mail hub 2.10.0 (`secure_hubs`): whether this hub requires an access token. */
  secure?: boolean;
}

/** Progress of a link started with hc_link_start (Tauri event "hc-link"). */
export type LinkEvent =
  | { state: "waiting"; expires_in_s: number }
  | { state: "failed"; error: string }
  | { state: "expired" }
  /** A signed-in device joined a link for the identity it already has: nothing changes. */
  | { state: "same"; address: string }
  /** An identity arrived: held in memory, nothing saved, until hc_link_confirm
   *  (adopt it with the hubs the user kept) or hc_link_discard (drop it).
   *  `from`: this device's identity now (confirming switches from it), or
   *  null on a fresh device; `to`, `name`: what arrived; `hubs`: the hubs
   *  that come with it, one row each. */
  | { state: "review"; from: string | null; to: string; name: string; hubs: HubRow[] };

/** Signed-in device: the waiting device a code names. */
export interface LinkLookup {
  code: string;
  address: string;
  /** null: not in this device's directory yet (rosters refresh about once a minute). */
  device_name: string | null;
  hubs: string[];
  /** A scanned QR named a hub this device doesn't use. */
  unknown_hub: string | null;
}

/** The real commands. Names and argument shapes match commands.rs. A `peer` argument of a command about one
 *  conversation (chat, markRead, draft, send, composing, sendRoute, deleteChat, loadOlder, refetchChat, forward...)
 *  is a chat key: a contact's address, or `<address>/<thread>` for one of its threads (lib/chatkey.ts). closeDm,
 *  openDm and setSendHub act on the key's contact, covering the main chat and all its threads. */
/** A checked hubchat://setup link (crates/hubchat-core/src/setup.rs). */
export interface SetupLink {
  hub: string;
  org: string;
  orgname: string;
  pc: string;
  ts: string | null;
  code: string;
  net: "tailscale" | "wifi";
  hubname: string;
  /** Mail hub 2.10.0 (`setup` v2): true when the link carries a one-time hub invite. */
  has_invite?: boolean;
}
export type SetupError = { kind: "not_setup" } | { kind: "needs_newer"; v: string } | { kind: "invalid"; param: string };
export interface ParsedSetup { link: SetupLink | null; error: SetupError | null }
export interface SetupReach { reachable: boolean; name: string | null; error: string | null }
/** An org the Orgtree install on this PC hosts (Windows/Linux; src-tauri/src/local_orgtree.rs). */
export interface LocalOrgtreeOrg { slug: string; name: string; address: string; remote_slug?: string }
/** Where a setup with one org stands: outcome null while waiting for its answer. */
export interface SetupState {
  outcome: "linked" | "expired" | null;
  code: string;
  orgname: string;
  pc: string;
  sent_at: string;
  at: string | null;
  reply_id: string | null;
}

/** Every command of the core, over `transport`: the same names and arguments whatever carries them. */
export const makeApi = ({ invoke, listen, mediaUrl }: Transport) => ({
  state: () => invoke<State>("hc_state"),
  uiState: (foreground: boolean, chat: string | null) => invoke<void>("hc_ui_state", { foreground, chat }),

  checkId: (id: string) => invoke<{ ok: boolean; error: string | null; max_len: number }>("hc_check_id", { id }),
  createIdentity: (id: string, name: string) => invoke<string>("hc_create_identity", { id, name }),
  restoreWords: (words: string) => invoke<string>("hc_restore_words", { words }),
  /** The lost-key screen: ask the key store again. */
  retryKey: () => invoke<void>("hc_retry_key"),
  /** The lost-key screen: remove this device's local data and start afresh. */
  startOver: () => invoke<void>("hc_start_over"),
  /** Settings › Devices › Sign out of this device: off the hubs' device lists (push included), key and local data forgotten. */
  signOut: () => invoke<string[]>("hc_sign_out"),
  /** The lost-key screen (Linux): adopt the identity currently in this session's key store. */
  useFoundIdentity: (expected: string) => invoke<void>("hc_use_found_identity", { expected }),
  /** The "restored from Hubchat's backup" notice was seen. */
  keyRestoredSeen: () => invoke<void>("hc_key_restored_seen"),
  recoveryWords: () => invoke<string[]>("hc_recovery_words"),
  recoverySaved: () => invoke<void>("hc_recovery_saved"),
  setProfile: (name: string, about: string) => invoke<void>("hc_set_profile", { name, about }),
  picture: (peer: string) => invoke<PictureRecord | null>("hc_picture", { peer }),
  picturePreview: (data: string) => invoke<{ data: string; width: number; height: number }>("hc_picture_preview", { data }),
  setPicture: (owner: string, data: string | null, crop?: PictureCrop) => invoke<PictureRecord>("hc_set_picture", { owner, data, crop }),
  setReadReceipts: (on: boolean) => invoke<void>("hc_set_read_receipts", { on }),
  setStatus: (status: MyStatus) => invoke<void>("hc_set_status", { status }),
  /** Block (`on`) or unblock a contact (Mail hub 2.6.0, hub feature `blocking`). */
  setBlocked: (address: string, on: boolean) => invoke<void>("hc_set_blocked", { address, on }),
  /** Whom we block, over every hub (Settings › Blocked contacts). */
  blocked: () => invoke<string[]>("hc_blocked"),
  /** The names of my hubs where my own address is in lockdown (Mail hub 2.6.0; set by another client). */
  ownLockdown: () => invoke<string[]>("hc_own_lockdown"),
  setLanguage: (language: string) => invoke<void>("hc_set_language", { language }),
  setNotifications: (n: NotifySettings) => invoke<void>("hc_set_notifications", { enabled: n.enabled, preview: n.preview, sound: n.sound, reactions: !!n.reactions }),
  /** Hubchat Web only: what each hub has of this browser's notifications (crates/hubchat-web, `hc_web_push`). */
  webPush: () => invoke<{ hubs: WebPushHub[] }>("hc_web_push"),
  setStayConnected: (on: boolean) => invoke<void>("hc_set_stay_connected", { on }),
  setPush: (on: boolean, distributor: string) => invoke<void>("hc_set_push", { on, distributor }),
  /** This device is in use (user 23:50Z): our other devices don't notify meanwhile. */
  setActive: (on: boolean) => invoke<void>("hc_set_active", { on }),
  /** The composer: our user edited the draft for `peer` (true), or stopped
   *  writing to it (false). The core sends typing heartbeats meanwhile,
   *  never the draft. */
  composing: (peer: string, on: boolean) => invoke<void>("hc_composing", { peer, on }),
  /** Settings › Devices: rename this device (empty: its own name again); the name it now has. */
  setDeviceName: (name: string) => invoke<string>("hc_set_device_name", { name }),

  probeHub: (input: string) => invoke<Probe>("hc_probe_hub", { input }),
  /** Probe a hub while attaching a candidate access token without saving it. */
  probeHubWithToken: (input: string, token: string | null) => invoke<Probe>("hc_probe_hub_with_token", { input, token }),
  /** A link's hub under each address it names: the likeliest that answers as `name`. */
  probeLinkHubs: (hubs: string[], name: string | null) => invoke<Probe>("hc_probe_link_hubs", { hubs, name }),
  addHub: (input: string) => invoke<string>("hc_add_hub", { input }),
  setHubEnabled: (url: string, enabled: boolean) => invoke<void>("hc_set_hub_enabled", { url, enabled }),
  setHubToken: (url: string, token: string) => invoke<void>("hc_set_hub_token", { url, token }),
  clearHubToken: (url: string) => invoke<void>("hc_clear_hub_token", { url }),
  redeemHubInvite: (url: string, invite: string, save = true) => invoke<RedeemHubInviteResult>("hc_redeem_hub_invite", { url, invite, save }),
  parseHubInvite: (input: string) => invoke<HubInviteLink>("hc_parse_hub_invite", { input }),
  readInviteFile: (source: string) => invoke<string>("hc_read_invite_file", { source }),
  probeHubInviteFile: (raw: string, hub?: string | null) => invoke<ProbeInviteFileResult>("hc_probe_hub_invite_file", { raw, hub: hub ?? null }),
  acceptHubInviteFile: (raw: string, hub?: string | null) => invoke<AcceptInviteFileResult>("hc_accept_hub_invite_file", { raw, hub: hub ?? null }),
  removeHub: (url: string, unregister: boolean) => invoke<void>("hc_remove_hub", { url, unregister }),
  retryNow: () => invoke<void>("hc_retry_now"),

  directory: () => invoke<Contact[]>("hc_directory"),
  resolve: (input: string) => invoke<Resolved>("hc_resolve", { input }),
  chats: () => invoke<ChatSummary[]>("hc_chats"),
  /** Every thread this device knows (Mail hub 2.7.0), open and closed, merged over the hubs that hold it. */
  threads: () => invoke<Thread[]>("hc_threads"),
  /** Make the thread `thread` with `contact` on a hub of ours that has threads. `existed`: a hub already had it and
   *  nothing was made (offer to open or reopen it). Rejects with the reason when no hub can. */
  createThread: (contact: string, thread: string) => invoke<{ thread: Thread; existed: boolean }>("hc_create_thread", { contact, thread }),
  /** Close (`open` false) or reopen a thread, for both sides: shown at once, told to every hub that holds it. */
  /** `of`: the `Thread.of` of the row it was picked on, so a thread that took the name since is not changed. */
  setThreadOpen: (contact: string, thread: string, open: boolean, of?: string) => invoke<void>("hc_set_thread_open", { contact, thread, open, of: of ?? null }),
  /** Cached or on-demand verified picture bytes for one thread (Mail hub 2.9.0+, `thread_pictures`). */
  threadPicture: (contact: string, thread: string) => invoke<PictureRecord | null>("hc_thread_picture", { contact, thread }),
  /** Set (`data` base64 input + optional `crop`) or remove (`data` null) a thread's picture. */
  setThreadPicture: (contact: string, thread: string, of: string | null, data: string | null, crop?: PictureCrop) =>
    invoke<PictureRecord>("hc_set_thread_picture", { contact, thread, of, data, crop: crop ?? null }),
  /** Hide a DM from the chat list, keeping every message and file. */
  closeDm: (peer: string) => invoke<void>("hc_close_dm", { peer }),
  /** Explicitly opening a DM restores its chat-list entry. */
  openDm: (peer: string) => invoke<void>("hc_open_dm", { peer }),
  /** A page of a chat, oldest first (lazy history): the newest `limit` before
   *  message `before`, or everything from message `from` on. */
  chat: (peer: string, o: { before?: Message | null; from?: Message | null; limit?: number } = {}) =>
    invoke<Message[]>("hc_chat", { peer, beforeAt: o.before?.created_at ?? null, beforeId: o.before?.id ?? null, fromAt: o.from?.created_at ?? null, fromId: o.from?.id ?? null, limit: o.limit ?? null }),
  /** Scrolling back past what this device holds: one older page of the
   *  chat from each hub this device started from now on. */
  loadOlder: (peer: string) => invoke<OlderPage>("hc_load_older", { peer }),
  /** Every connected hub's whole history of the chat (the Re-fetch entry). */
  refetchChat: (peer: string) => invoke<Refetched>("hc_refetch_chat", { peer }),
  message: (id: string) => invoke<Message | null>("hc_message", { id }),
  send: (msg: NewOutgoing) => invoke<void>("hc_send", { msg }),
  /** What forwarding these messages would take (asked before the picker's Send). */
  forwardCheck: (ids: string[]) => invoke<ForwardCheck[]>("hc_forward_check", { ids }),
  /** Forward the stored message `source` to `peer` as the new message `id`. The core builds it from its own
   *  copy (text, files, who wrote it): nothing but the three names comes from here. */
  /** `of`: for a thread, the `Thread.of` it had when it was picked in the Forward window. */
  forward: (id: string, peer: string, source: string, of?: string) => invoke<void>("hc_forward", { id, peer, source, of: of ?? null }),
  draftAnswers: (peer: string) => invoke<DraftAnswers | null>("hc_draft_answers", { peer }),
  setDraftAnswers: (peer: string, answers: DraftAnswers, of?: string) => invoke<void>("hc_set_draft_answers", { peer, answers, of: of ?? null }),
  /** Which of `ids` are question cards in this chat, each with the first
   *  answer to it, however far back (what settles them). */
  cardAnswers: (peer: string, ids: string[]) => invoke<Message[]>("hc_card_answers", { peer, ids }),
  /** Every message in this chat that replies to message `id` (a multi-reply among them), oldest first, found by
   *  the stored link however far back or out of time order (Message info's Replies). */
  replies: (peer: string, id: string) => invoke<Message[]>("hc_replies", { peer, id }),
  retry: (id: string) => invoke<void>("hc_retry", { id }),
  removeAttachment: (messageId: string, localId: string) => invoke<void>("hc_remove_attachment", { messageId, localId }),
  cancelTransfer: (localId: string) => invoke<void>("hc_cancel_transfer", { localId }),
  transfers: (after: string | null = null) => invoke<TransferPage>("hc_transfers", { after }),
  transferHistory: (after: string | null = null) => invoke<TransferHistoryPage>("hc_transfer_history", { after }),
  download: (messageId: string, localId: string, freshCopy = false) => invoke<void>("hc_download", { messageId, localId, freshCopy }),
  markRead: (peer: string) => invoke<void>("hc_mark_read", { peer }),
  sendRoute: (peer: string) => invoke<SendRoute>("hc_send_route", { peer }),
  /** Pin a chat to a hub; null = Automatic. */
  setSendHub: (peer: string, hub: string | null) => invoke<void>("hc_set_send_hub", { peer, hub }),
  deleteMessage: (id: string) => invoke<void>("hc_delete_message", { id }),
  cancelMessage: (id: string) => invoke<CancelMessageResult>("hc_cancel_message", { id }),
  deleteChat: (peer: string) => invoke<void>("hc_delete_chat", { peer }),
  react: (id: string, emoji: string, op: "add" | "remove") => invoke<void>("hc_react", { id, emoji, op }),
  draft: (peer: string) => invoke<string | null>("hc_draft", { peer }),
  /** `of`: the thread the box is open on (`Thread.of`); a save for a thread that has gone is not kept. */
  setDraft: (peer: string, body: string, of?: string) => invoke<void>("hc_set_draft", { peer, body, of: of ?? null }),
  fileInfo: (source: string) => invoke<{ name: string; bytes: number }>("hc_file_info", { source }),
  /** Android: open the system camera and return its staged FileProvider content:// URI, or null on cancel. */
  takePhoto: () => invoke<string | null>("hc_take_photo"),
  /** Android: keep the camera cache aware of captures referenced by unsent drafts and in-flight sends. */
  setDraftCaptures: (sources: string[], sending?: string[]) =>
    invoke<void>("hc_set_draft_captures", { sources, sending: sending ?? [] }),
  /** An image attachment's bytes for its preview (fetched from the hub once
   *  if this device hasn't got it; never into Downloads). */
  attachmentPreview: (messageId: string, localId: string) => invoke<ArrayBuffer>("hc_attachment_preview", { messageId, localId }),
  /** An image the composer holds, for its thumbnail. */
  filePreview: (source: string, name: string) => invoke<ArrayBuffer>("hc_file_preview", { source, name }),
  /** Where a chat's player reads a video or audio attachment: the hcmedia scheme answers its ranges from this
   *  device's copy or the hub, saving nothing (src-tauri/src/media.rs). Null: no player here. */
  mediaUrl: (messageId: string, localId: string): string | null => mediaUrl(messageId + "/" + localId),
  /** The clipboard, read natively (desktop: the right-click menu's Paste). */
  clipboardText: () => invoke<string | null>("hc_clipboard_text"),
  clipboardImage: () => invoke<ArrayBuffer>("hc_clipboard_image"),
  /** A pasted image (or a sketch) saved as a file the composer can attach; its path. On Android, whose WebView can't
   *  hand Tauri a raw body, the bytes go as one base64 string (src-tauri/src/media.rs pasted_bytes). */
  savePasted: (name: string, data: Uint8Array) => invoke<string>("hc_save_pasted", androidApp() ? { b64: base64(data) } : data, { headers: { "x-name": name } }),
  // Android's in-app updates (src-tauri/src/appupdate.rs)
  /** A newer Hubchat for this phone, from the release feed (`feed`: test builds only). */
  appUpdateCheck: (feed?: string | null) => invoke<AppUpdate | null>("hc_app_update_check", { feed: feed ?? null }),
  /** Download, verify and hand to Android: "permission" (allow it first) or "installing". */
  appUpdateInstall: (url: string, signature: string, version: string) => invoke<string>("hc_app_update_install", { url, signature, version }),
  /** Open Android's "Install unknown apps" setting for Hubchat. */
  appUpdateAllow: () => invoke<void>("hc_app_update_allow"),
  /** Android installer's last word: "", "confirm", "done" or "failed: …". */
  appUpdateState: () => invoke<string>("hc_app_update_state"),
  onAppUpdateProgress: (f: (done: number, total: number) => void): Promise<UnlistenFn> => listen<[number, number]>("app-update-progress", (e) => f(e.payload[0], e.payload[1])),
  // the tray menu (desktop; src-tauri/src/tray.rs)
  /** The updater's state, for the tray's update rows. */
  trayUpdates: (updates: TrayUpdates) => invoke<void>("hc_tray_updates", { updates }),
  /** Start with Windows on or off; the value now in effect. */
  setAutostart: (on: boolean) => invoke<boolean>("hc_set_autostart", { on }),
  /** Whether closing the window quits Hubchat (otherwise it stays in the tray). */
  exitOnClose: () => invoke<boolean>("hc_exit_on_close"),
  setExitOnClose: (on: boolean) => invoke<boolean>("hc_set_exit_on_close", { on }),
  /** Quit Hubchat (desktop), as the tray's Quit Hubchat does. */
  quit: () => invoke<void>("hc_quit"),
  /** A click in the tray asks the updater for something (lib/tray.ts). */
  onTray: (f: (a: TrayAsk) => void): Promise<UnlistenFn> => listen<TrayAsk>("hc-tray", (e) => f(e.payload)),
  /** A setting was changed in the tray: read it again. */
  onSettingsChanged: (f: () => void): Promise<UnlistenFn> => listen("hc-settings", () => f()),
  devices: () => invoke<Devices>("hc_devices"),
  saveRecovery: (dest: string | null) => invoke<string>("hc_save_recovery", { dest }),

  // linking a device (src-tauri/src/link.rs)
  /** Join a link (any device). With `code` it joins the code another device shows
   *  (hc_link_offer) instead of making its own; either way "hc-link" events follow,
   *  ending in "review" (or "same": a signed-in device that already is that identity).
   *  `aliases`: the other addresses the link named for `hub` (not kept as extra hubs). */
  linkStart: (hub: string, deviceName: string, code?: string | null, aliases?: string[] | null, token?: string | null, invite?: string | null) =>
    invoke<LinkStart>("hc_link_start", { hub, deviceName, code: code ?? null, aliases: aliases ?? null, token: token ?? null, invite: invite ?? null }),
  /** Signed-in device: a one-time code (and QR) for a new device to scan or type. */
  linkOffer: (hub?: string | null) => invoke<LinkStart>("hc_link_offer", { hub: hub ?? null }),
  parseLink: (input: string) => invoke<ParsedLink>("hc_parse_link", { input }),
  linkCancel: () => invoke<void>("hc_link_cancel"),
  /** After a "review" event: adopt the identity that arrived with exactly these
   *  hub addresses, in this order. On a signed-in device it first leaves `from`
   *  (signed out on v2 hubs; key, chats, hubs and settings forgotten): that is
   *  the switch. Returns the new address. */
  linkConfirm: (hubs: string[]) => invoke<string>("hc_link_confirm", { hubs }),
  /** After a "review" event: drop what arrived; nothing changes. */
  linkDiscard: () => invoke<void>("hc_link_discard"),
  linkLookup: (input: string) => invoke<LinkLookup>("hc_link_lookup", { input }),
  linkApprove: (code: string) => invoke<string>("hc_link_approve", { code }),
  keyQr: () => invoke<string>("hc_key_qr"),
  restoreQr: (text: string) => invoke<string>("hc_restore_qr", { text }),
  keyFileExport: (passphrase: string, dest: string) => invoke<void>("hc_key_file_export", { passphrase, dest }),
  keyFileImport: (source: string, passphrase: string) => invoke<string>("hc_key_file_import", { source, passphrase }),
  onLink: (f: (e: LinkEvent) => void): Promise<UnlistenFn> => listen<LinkEvent>("hc-link", (e) => f(e.payload)),

  // Scan setup code (src-tauri/src/commands.rs)
  parseSetup: (input: string) => invoke<ParsedSetup>("hc_parse_setup", { input }),
  /** Any ok /healthz answer from `hub` within 5 s; `hubname` is only logged. */
  setupCheck: (hub: string, hubname: string) => invoke<SetupReach>("hc_setup_check", { hub, hubname }),
  /** Android: whether a package is installed; null where it can't be told. */
  appInstalled: (pkg: string) => invoke<boolean | null>("hc_app_installed", { package: pkg }),
  /** Android: open "get_tailscale" (its store page), "open_tailscale", "wifi_settings", "connection_notification", or "app_settings". */
  openApp: (what: "get_tailscale" | "open_tailscale" | "wifi_settings" | "connection_notification" | "app_settings") => invoke<boolean>("hc_open_app", { what }),
  /** Windows: the orgs the Orgtree install on this PC hosts (its local-orgs.json, when an
   *  Orgtree is registered); Contact info's "Orgtree org" badge opens them. Elsewhere none. */
  localOrgtreeOrgs: () => invoke<LocalOrgtreeOrg[]>("hc_local_orgtree_orgs"),
  /** Start (or bring forward) the registered Orgtree on one of them; rejects when it can't. */
  openOrgtreeOrg: (slug: string) => invoke<void>("hc_open_orgtree_org", { slug }),
  /** Windows: this PC's Orgtree opens orgtree:// links (4.5.9 or later): Orgtree mention chips may open. */
  orgtreeLinks: () => invoke<boolean>("hc_orgtree_links"),
  /** Open an Orgtree mention's target (`token`), or just its org (`token` null), in this PC's Orgtree
   *  through an orgtree:// link (Orgtree's docs/rust-engine/orgtree-links.md); rejects when it can't. */
  openOrgtreeLink: (org: string, token: string | null) => invoke<void>("hc_open_orgtree_link", { org, token }),
  /** Android: whether this device's traffic goes through a VPN now; null where it can't be told. */
  vpnActive: () => invoke<boolean | null>("hc_vpn_active"),
  /** Android 17 (API 37+): runtime state of ACCESS_LOCAL_NETWORK ("not_needed" elsewhere). */
  localNetworkPermission: () => invoke<LocalNetworkPermission>("hc_local_network_permission"),
  /** Android 17 (API 37+): request ACCESS_LOCAL_NETWORK in context (never at cold start). */
  requestLocalNetworkPermission: () => invoke<LocalNetworkPermission>("hc_request_local_network_permission"),
  /** Whether `input` targets a LAN address (excluding Tailscale and loopback). */
  isLocalNetworkTarget: (input: string) => invoke<boolean>("hc_is_local_network_target", { input }),
  /** Join the setup link's hub and send its org the code; returns the chat to open. */
  setupStart: (input: string, name: string) => invoke<string>("hc_setup_start", { input, name }),
  setupStatus: (org: string) => invoke<SetupState | null>("hc_setup_status", { org }),

  /** Android: the chat a tapped notification named, taken once. */
  takePendingChat: () => invoke<string | null>("hc_take_pending_chat"),
  /** The hubchat:// link the system opened the app with, taken once. */
  takePendingLink: () => invoke<string | null>("hc_take_pending_link"),
  /** Desktop: a hubchat:// link arrived while Hubchat runs (take it). */
  onPendingLink: (f: () => void): Promise<UnlistenFn> => listen("hc-link-pending", () => f()),
  /** A .mailhub-invite file the system opened the app with, taken once. */
  takePendingInviteFile: () => invoke<PendingInviteFile | null>("hc_take_pending_invite_file"),
  /** Desktop: a .mailhub-invite file arrived while Hubchat runs (take it). */
  onPendingInviteFile: (f: () => void): Promise<UnlistenFn> => listen("hc-invite-file-pending", () => f()),
  /** Open a downloaded attachment (or, desktop, show it in its folder). */
  openAttachment: (messageId: string, localId: string, reveal: boolean) => invoke<void>("hc_open_attachment", { messageId, localId, reveal }),

  // diagnostics (src-tauri/src/trace.rs)
  logInfo: () => invoke<LogInfo>("hc_log_info"),
  /** Verbose logging on or off: applied at once, kept for the next start. */
  setVerboseLogging: (on: boolean) => invoke<LogInfo>("hc_set_verbose_logging", { on }),
  /** Desktop: show the logs folder in the file manager. */
  openLogsFolder: () => invoke<void>("hc_open_logs_folder"),

  onEvent: (f: (e: HcEvent) => void): Promise<UnlistenFn> => listen<HcEvent>("hc", (e) => f(e.payload)),
});

export const tauriApi = makeApi({ invoke, listen, mediaUrl: (path) => convertFileSrc(path, "hcmedia") });

export type Api = typeof tauriApi;

/** What the UI calls: the real commands, or the mock when not in Tauri. */
export const api: Api = { ...tauriApi };

/** Replace the implementation (the browser mock). Call before rendering. */
export function installApi(impl: Api): void {
  Object.assign(api, impl);
}

/** True inside the Tauri webview (desktop or Android). */
export const isTauri: boolean = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** True in Hubchat Web: the real core runs in this page's worker and there is no native shell. The web
 *  entry (src/web/main.ts) sets the mark before any other module loads. */
export const isWeb: boolean = typeof window !== "undefined" && "__HUBCHAT_WEB__" in window;
/** The Android app (not a phone's browser running Hubchat Web, which saves through its own worker). Its WebView turns
 *  a binary invoke body into a JSON array of numbers: a 5 MB sketch became ~20 MB of JSON and over 100 MB of parsed
 *  values (sketch review, docket hubchat-take-in-itamar-s-sketch-sketch-on-it-fea), so big bytes go as base64. */
const androidApp = (): boolean => !isWeb && typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);
function base64(data: Uint8Array): string {
  let s = "";
  for (let i = 0; i < data.length; i += 0x8000) s += String.fromCharCode(...data.subarray(i, i + 0x8000));
  return btoa(s);
}

/** A fresh client-side message id (the hub dedupes retries by it). */
export function newId(): string {
  return crypto.randomUUID().replace(/-/g, "");
}
