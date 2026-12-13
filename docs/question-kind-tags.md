# Question kind tags

User ruling 2026-10-15 00:25Z: keep kind tags that change how a message is
presented or used, namely Question. Message, Status, Request, Decision and
unknown kinds have no tag in Hubchat. This is a shared-renderer display change;
message kind data, storage and hub transport remain as before. The subsequent
00:27Z user ruling extends this to every kind-specific presentation: all
non-question kinds are treated exactly as plain messages.

`MessageView` uses the existing question-card header as its only kind tag.
Its screen-reader prefix likewise names only Question. Question choices,
pick state, Reply hints, settled/skip state and jump actions are unchanged.

## Retirement of `kind="request"` (2026-12-13)

User ruling 2026-12-13 17:01Z (`retire-the-request-message-kind-mail-hub-rejects`):
`kind="request"` is retired across the protocol. Mail hub 2.10.0 rejects sends
with `kind="request"` (HTTP 400 on both `/api/send` and `/api/threads/send`),
and Orgtree 4.12.0 removes `"request"` from `orgtree_message` and its API paths.

Hubchat never sends `kind="request"` (outgoing messages send either no `kind`
or `kind="question"` for Options/questions). Historical messages already stored
or received with `kind="request"` remain readable and continue to render as
normal plain messages (with no tag and no question-card interpretation).

## Kind presentation inventory and disposition

- `Conversation.tsx` now starts a new incoming message group by kind only for
  Question. Request/Decision/Status use the same spacing rules as plain messages;
  time gaps and direction changes still start groups for every message.
- `MessageInfo.tsx` drops the Kind row. This includes questions: their transcript
  header already identifies them and the details row added no interaction or
  information. The coordinator explicitly allowed dropping this row for questions.
- `ChatList.tsx` already prefixes only incoming Question previews. Its filters
  and the org/session chips describe contact types, not message kinds.
- `base.css` removes the now-unused decision/status tag color classes.
- Question kind checks in `questions.ts`, `answers.ts` and `Conversation.tsx`
  control card settlement/answers; they remain unchanged.

## Focused proof

`tools/proof-question-tags-renderer.mjs` bundles the real `MessageView` and
mounts it under each `PlatformCtx` value. It covers message/status/request/
decision/unknown/null/question, both incoming and outgoing. Boolean absence
checks avoid reporting React objects. Controls check body/data preservation,
question buttons, current picks, pick/Reply actions, answered/skipped locks,
jump-to-answer actions and free-response questions. It mounts the real
Conversation with synthetic state to verify grouping and MessageInfoBody to
verify removal of the Kind row. It also checks removal of the unused CSS.

Run inside Rig's shared lock and kernel Job, with existing dependencies read
in place and all output/TEMP under its assigned C build scope. Set
`HUBCHAT_DEPENDENCY_ROOT`, `HUBCHAT_DOM_DEPENDENCY_ROOT`,
`HUBCHAT_RENDERER_OUT`, and `HUBCHAT_JOB_CONTAINED=1`, then run:

```powershell
node tools/proof-question-tags-renderer.mjs
```

Green leaves `HUBCHAT_KIND_TAG_BASE` unset. Red sets it to `c2c5f6c`;
`MessageView.tsx`, `Conversation.tsx` and `MessageInfo.tsx` are substituted
through the bundler, with no source mutation; the CSS check reads the base blob.
## Measured verification: 2026-10-15, Rig round 445

Rig-sol-b verified committed Hubchat `0ddfa14` with the original product patch
and runner-only `6856b2f`, using the shared lock and kernel Job. Green passes
147/147 and exits0 in1s. Exact `c2c5f6c` components/CSS produce exactly45
expected failures:24 removed tag/prefix checks,14 redundant info rows,6
grouping checks and1 CSS check. All102 controls pass; red exits0 in2s because
the failed names match exactly. Normal Hubchat typecheck passes.

The initial runner completed147 assertions but remained alive until Job
timeout124/91s. That receipt is preserved and excluded as a complete run.
The corrected runner unmounts, closes the DOM, writes JSON synchronously and
flushes final stdout before exiting with the computed status. Both committed
green/red reruns finish normally with unchanged product code and assertions.

These are mounted synthetic desktop/Android context fixtures, not native
device acceptance. There was no app build, install, live-data change or real
conversation send. Exact receipts are in Rig's round445 hand-in; no transport
or native behavior changed in this feature.
The coordinator integrated the checked source locally at main `0ddfa14`;
it was not yet included in a built alpha at that point.
