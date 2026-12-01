// A chat that has an incoming question card waiting for an answer (the taskbar dot's rule, docket
// hubchat-notification-pip-stuck-on-with-no-unread).

/** What the marker on a chat says to a screen reader and on hover. */
export const needsAnswerLabel = (n: number): string => n + (n === 1 ? " question needs" : " questions need") + " your answer";

export type RowClick = { to: "open" } | { to: "question"; id: string };

/** What a click on a chat row does: open the chat, or open it and show its oldest pending card. New unread messages
 *  win: the chat opens at them, not at a card that may be far above them (USER 2026-12-01 mcd6d38223584 "if a new
 *  message arrives in a chat i dont have focused and i click on it, it should show the message"). */
export const rowClick = (c: { needs_answer: number; first_question?: string | null; unread?: number }, canShow: boolean): RowClick =>
  canShow && !(c.unread && c.unread > 0) && c.needs_answer > 0 && c.first_question ? { to: "question", id: c.first_question } : { to: "open" };
