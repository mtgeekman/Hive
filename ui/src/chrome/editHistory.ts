// Undo and redo for the CLAUDE.md editor. A text box's own history goes when the box leaves the page
// or its value is set from outside, as a switch of file, the formatted view or a session's accepted
// change does, so each file keeps its own, for as long as the editor is open.

export type History = {
  /** What the text read before each step, oldest first. */
  past: string[];
  /** What the steps undone led to, nearest last. */
  future: string[];
  /** When typing last changed the text; 0 when the next typing starts a step of its own. */
  typedAt: number;
};

export const NO_HISTORY: History = { past: [], future: [], typedAt: 0 };

/** The most steps a file keeps, each a whole copy of the text. */
export const HISTORY_MAX = 100;
/** Typing with no longer pause than this undoes as one step. */
export const TYPING_GAP_MS = 800;

/**
 * The history after the text changed from `before`. `typedAt` is the time, for typing, which joins
 * the step before it while the user keeps going; null for a change that is a step of its own.
 */
export function recorded(history: History, before: string, typedAt: number | null): History {
  if (typedAt !== null && history.typedAt > 0 && typedAt - history.typedAt < TYPING_GAP_MS && history.past.length > 0) {
    return { past: history.past, future: [], typedAt };
  }
  return { past: [...history.past, before].slice(-HISTORY_MAX), future: [], typedAt: typedAt ?? 0 };
}

/** One step back from `now`: the history and the text; null with nothing to undo. */
export function undone(history: History, now: string): { history: History; text: string } | null {
  const text = history.past[history.past.length - 1];
  if (text === undefined) return null;
  return { history: { past: history.past.slice(0, -1), future: [...history.future, now], typedAt: 0 }, text };
}

/** One step forward from `now`: the history and the text; null with nothing to redo. */
export function redone(history: History, now: string): { history: History; text: string } | null {
  const text = history.future[history.future.length - 1];
  if (text === undefined) return null;
  return { history: { past: [...history.past, now], future: history.future.slice(0, -1), typedAt: 0 }, text };
}

/** Which of the two a key asks for: Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z. */
export function historyKey(e: { key: string; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }): "undo" | "redo" | null {
  if (!e.ctrlKey || e.altKey) return null;
  const key = e.key.toLowerCase();
  if (key === "z") return e.shiftKey ? "redo" : "undo";
  return key === "y" && !e.shiftKey ? "redo" : null;
}
