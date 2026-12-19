// A conversation header's steps when its row is short (desktop `.conv-head`: the chat/DM and thread header, and the
// feed header). The user 2026-12-19 m10a85214f92f "Fix both the same way"; ruling of the lead (option 1): the name and
// the status line truncate first, down to NAME_MIN; then the avatar hides; then the header's one labelled button
// (`.head-lbl`, its label `.head-lbl-t`) shows only its icon, its label kept in its title and aria-label. Icon buttons
// never give way; a header without a labelled button stops after the avatar. A part that gives way stays measurable
// (`.head-off`), as the chat header's status line does (Conversation.tsx useLineParts), so no width depends on what is
// shown. Below the last step a header stays as it was. The hook that measures a header is lib/useHeadFit.ts; this
// file stays free of React so that its logic test runs in node.

export const NAME_MIN = 40;
/** 0 all shows; 1 the avatar hides; 2 the labelled button shows only its icon too. */
export type HeadFit = 0 | 1 | 2;

/** The step a row of `room` px takes, from the widths it has: `pad` its padding, `gap` its column gap, `avatar` the
 *  avatar's width, `buttons` the icon buttons' widths, `label` the labelled button's full width (0 when it has none). The name is the row's one other item. */
export function headFit(o: { room: number; pad: number; gap: number; avatar: number; buttons: number[]; label: number }): HeadFit {
  const items = o.buttons.length + (o.label ? 1 : 0);
  const fixed = o.pad + NAME_MIN + o.buttons.reduce((w, b) => w + b, 0) + items * o.gap;
  const need = (av: boolean, lbl: number) => fixed + (av ? o.avatar + o.gap : 0) + lbl;
  if (o.room >= need(true, o.label)) return 0;
  if (o.room >= need(false, o.label) || !o.label) return 1;
  return 2;
}
