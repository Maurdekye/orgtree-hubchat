// Browser fixture for the production composer. Chromium's fake microphone
// supplies a real MediaStream. No IPC, physical device or hub.
import { createRoot } from "react-dom/client";
import { AttMedia } from "../src/components/AttMedia";
import { Composer } from "../src/components/Composer";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { recordVoice } from "../src/lib/voice";
import { mediaFormat } from "../src/lib/media";
import "../src/styles/tokens.css";
import "../src/styles/base.css";
import "../src/styles/mobile.css";

if (!location.search.includes("fake-microphone")) throw Error("Use the isolated fake microphone fixture");
const test = window as any;
const root = createRoot(document.getElementById("root")!);
test.smallLimit = () => new Promise(resolve => {
  const take = recordVoice(128, () => setTimeout(take.stop, 850), resolve);
});
test.sent = [];
test.staged = [];
test.streams = [];
test.micRequests = 0;
test.format = mediaFormat;
test.renderChat = (thread = false, of = "first") => {
  root.render(<Composer ref={r => { test.composer = r; }} c={undefined} peer={thread ? "org.note.123456/notes" : "org.note.123456"} of={thread ? of : undefined}
    hubs={[]} replies={[]} picked={[]} pos={new Map()} cardState={() => "unknown"}
    onCancelReply={() => {}} onRemoveReply={() => {}} onUnpick={() => {}} onSent={() => { test.consumed = true; }} />);
};
Object.assign(api, mockApi, {
  fileInfo: async () => ({ name: "retain.txt", bytes: 7 }),
  // (with text in the box there is no button: tools/voice-note.test.mjs)
  draft: async () => "",
  setDraft: async () => { test.saved = true; },
  savePasted: async (name: string, bytes: Uint8Array) => {
    test.staged.push({ name, bytes });
    return "fixture/" + name;
  },
  send: async (m: unknown) => {
    test.sent.push(m);
    if (test.fail) throw new Error("Queue unavailable");
  },
});
const original = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
navigator.mediaDevices.getUserMedia = async constraints => {
  test.micRequests++;
  if (test.deny) throw new DOMException("Denied", "NotAllowedError");
  if (test.defer) await new Promise<void>(resolve => { test.resume = resolve; });
  const stream = await original(constraints);
  test.streams.push(stream);
  return stream;
};
test.showFiles = () => {
  const { name, bytes } = test.staged[0];
  const url = URL.createObjectURL(new Blob([bytes], { type: mediaFormat(name)![1] }));
  api.mediaUrl = () => url;
  root.render(<>{["sent", "received"].map(id => <AttMedia key={id}
    a={{ name, bytes: bytes.length, local_id: id } as any}
    m={{ id, peer: "org.note.123456", outgoing: id === "sent" } as any}
    fallback={<button>Download</button>} />)}</>);
};
test.renderChat();
