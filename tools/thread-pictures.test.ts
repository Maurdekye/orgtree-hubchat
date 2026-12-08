// Hubchat thread pictures (Mail hub 2.8.0+ `thread_pictures`): pure UI gating logic.
// Run: node --test tools/thread-pictures.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { pictureHubsKey, threadPictureWhyNot } from "../src/lib/threads.ts";

test("threadPictureWhyNot allows when any connected hub holding the thread supports thread_pictures", () => {
  const oldHub = { url: "http://old:8765", name: "Depot", state: "connected", features: ["threads"] };
  const capHub = { url: "http://cap:8765", name: "Office", state: "connected", features: ["threads", "thread_pictures"] };
  const downHub = { url: "http://cap:8765", name: "Office", state: "disconnected", features: ["threads", "thread_pictures"] };

  assert.equal(threadPictureWhyNot({ hubs: ["http://cap:8765"] }, [oldHub, capHub]), null);
  assert.equal(threadPictureWhyNot({ hubs: ["http://old:8765", "http://cap:8765"] }, [oldHub, capHub]), null);

  const why = threadPictureWhyNot({ hubs: ["http://old:8765"] }, [oldHub, capHub]);
  assert.ok(why && why.includes("Depot") && why.includes("thread pictures"), String(why));

  const whyDown = threadPictureWhyNot({ hubs: ["http://cap:8765"] }, [downHub]);
  assert.ok(whyDown && /connected/i.test(whyDown), String(whyDown));
});

test("pictureHubsKey changes when a connected hub gains or loses a picture feature", () => {
  const before = [{ url: "http://primordial:8765", state: "connected", features: ["threads"] }];
  const after = [{ url: "http://primordial:8765", state: "connected", features: ["threads", "thread_pictures"] }];
  const same = [{ url: "http://primordial:8765", state: "connected", features: ["threads", "reactions"] }];

  assert.notEqual(pictureHubsKey(before, "thread_pictures"), pictureHubsKey(after, "thread_pictures"));
  assert.equal(pictureHubsKey(before, "thread_pictures"), pictureHubsKey(same, "thread_pictures"));
  assert.equal(pictureHubsKey(null, "thread_pictures"), "");
});
