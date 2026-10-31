// Automatic lists in the message box (item 65): a new line after `1. text` starts `2. `, and after
// `a. text` starts `b. `. A new line after an item with no text ends the list, if it has an item above
// it; alone it has no list to end, and starts the next (the user, 2026-10-31). An item started above
// others moves on the numbers it would repeat (item 86).

/**
 * What a new line at the cursor does to a list: the characters from `from` to `to` become `words`,
 * and the cursor goes to `cursor`. One edit, so Ctrl+Z takes back the new item and the numbers
 * moved together.
 */
export type ListEdit = { from: number; to: number; words: string; cursor: number };

/** A list item's start: its indent, its number or one letter, its `.` or `)`, the space after. */
const ITEM = /^([ \t]*)(\d{1,3}|[a-zA-Z])([.)])[ \t]+/;

function next(marker: string): string | null {
  if (/^\d/.test(marker)) return String(Number(marker) + 1);
  // The list's letters end at z: a new line after it is only a new line.
  return /^[zZ]$/.test(marker) ? null : String.fromCharCode(marker.charCodeAt(0) + 1);
}

/** Whether a line is further in than `indent`, so belongs to the item above it. */
function furtherIn(line: string, indent: string): boolean {
  return line.startsWith(indent) && /^[ \t]/.test(line.slice(indent.length)) && line.trim() !== "";
}

/** Whether the line at `start` has an item of its own list above it: same indent, close and kind. */
function itemAbove(text: string, start: number, indent: string, marker: string, close: string): boolean {
  for (let end = start - 1; end >= 0; ) {
    const from = text.lastIndexOf("\n", end - 1) + 1;
    const line = text.slice(from, end);
    const item = ITEM.exec(line);
    if (item && item[1] === indent) return item[3] === close && /^\d/.test(item[2]!) === /^\d/.test(marker);
    if (!furtherIn(line, indent)) return false;
    end = from - 1;
  }
  return false;
}

/**
 * The lines after `from` (a line's end, or -1 at the box's end) with each item of the list that
 * would repeat a number given the next: `to` is where the last of them ends, and `moved` is what the
 * text from `from` to `to` becomes. A line further in belongs to the item above it and is passed
 * over. The first item that repeats nothing, a blank line or any other line ends the walk, so a list
 * that already skips a number, or numbers every item `1.`, keeps its own numbers.
 */
function following(text: string, from: number, indent: string, close: string, given: string): { to: number; moved: string } {
  let moved = "";
  let to = from;
  let repeated = given;
  for (let end = from; end >= 0 && end < text.length; ) {
    const start = end + 1;
    end = text.indexOf("\n", start);
    const line = text.slice(start, end < 0 ? text.length : end);
    const item = ITEM.exec(line);
    if (item && item[1] === indent && item[3] === close) {
      const bumped = item[2] === repeated ? next(repeated) : null;
      if (bumped === null) break;
      const at = start + indent.length;
      moved += text.slice(to, at) + bumped;
      to = at + repeated.length;
      repeated = bumped;
    } else if (!furtherIn(line, indent)) break;
  }
  return { to, moved };
}

/**
 * What a new line at `at` does in `text`, or `null` when it is an ordinary new line: the cursor is
 * not in the text of a list item, or the list has no next letter. What the line holds after the
 * cursor moves to the new item with it.
 */
export function listEdit(text: string, at: number): ListEdit | null {
  const start = text.lastIndexOf("\n", at - 1) + 1;
  const end = text.indexOf("\n", at);
  const line = text.slice(start, end < 0 ? text.length : end);
  const item = ITEM.exec(line);
  if (!item || at - start < item[0].length) return null;
  if (line.slice(item[0].length).trim() === "" && itemAbove(text, start, item[1]!, item[2]!, item[3]!)) {
    return { from: start, to: start + line.length, words: "", cursor: start };
  }
  const marker = next(item[2]!);
  if (marker === null) return null;
  const started = `\n${item[1]!}${marker}${item[3]!} `;
  const rest = end < 0 ? null : following(text, end, item[1]!, item[3]!, marker);
  if (rest === null || rest.moved === "") return { from: at, to: at, words: started, cursor: at + started.length };
  return { from: at, to: rest.to, words: started + text.slice(at, end) + rest.moved, cursor: at + started.length };
}
