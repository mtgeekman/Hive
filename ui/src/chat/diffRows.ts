// What a proposed change to a CLAUDE.md or a skill's file changes (item 188), side by side: by
// line for the raw text, with the changed words picked out inside a changed line, and by
// paragraph for the formatted Markdown, a changed paragraph's changed words marked inside it
// unless more than half of them changed (item 199, decided 2026-11-05; whole until then).

/** One step of a diff: in both, only in the old text, or only in the new. */
export type Step<T> = { kind: "same"; a: T; b: T } | { kind: "del"; a: T } | { kind: "add"; b: T };

/**
 * The most cells the longest-common-subsequence table may take: a change past it is shown as
 * all of the old text replaced by all of the new, which is still the truth, only coarser.
 */
export const DIFF_CELLS_MAX = 4_000_000;

/** The steps from `a` to `b`, keeping the longest run of units both share. */
export function diff<T>(a: readonly T[], b: readonly T[], same: (x: T, y: T) => boolean = (x, y) => x === y): Step<T>[] {
  // What both start and end with costs no table.
  let head = 0;
  while (head < a.length && head < b.length && same(a[head]!, b[head]!)) head += 1;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && same(a[a.length - 1 - tail]!, b[b.length - 1 - tail]!)) tail += 1;
  const steps: Step<T>[] = [];
  for (let i = 0; i < head; i += 1) steps.push({ kind: "same", a: a[i]!, b: b[i]! });
  const midA = a.slice(head, a.length - tail);
  const midB = b.slice(head, b.length - tail);
  const n = midA.length;
  const m = midB.length;
  if ((n + 1) * (m + 1) > DIFF_CELLS_MAX) {
    for (const x of midA) steps.push({ kind: "del", a: x });
    for (const y of midB) steps.push({ kind: "add", b: y });
  } else {
    // longest[i][j]: the longest shared run of midA from i and midB from j.
    const width = m + 1;
    const longest = new Uint32Array((n + 1) * width);
    for (let i = n - 1; i >= 0; i -= 1) {
      for (let j = m - 1; j >= 0; j -= 1) {
        longest[i * width + j] = same(midA[i]!, midB[j]!) ? longest[(i + 1) * width + j + 1]! + 1 : Math.max(longest[(i + 1) * width + j]!, longest[i * width + j + 1]!);
      }
    }
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (same(midA[i]!, midB[j]!)) {
        steps.push({ kind: "same", a: midA[i]!, b: midB[j]! });
        i += 1;
        j += 1;
      } else if (longest[(i + 1) * width + j]! >= longest[i * width + j + 1]!) {
        steps.push({ kind: "del", a: midA[i]! });
        i += 1;
      } else {
        steps.push({ kind: "add", b: midB[j]! });
        j += 1;
      }
    }
    for (; i < n; i += 1) steps.push({ kind: "del", a: midA[i]! });
    for (; j < m; j += 1) steps.push({ kind: "add", b: midB[j]! });
  }
  for (let k = tail; k > 0; k -= 1) steps.push({ kind: "same", a: a[a.length - k]!, b: b[b.length - k]! });
  return steps;
}

/** A row of the side-by-side view: what stands on each side, either side possibly empty. */
export type Row = { kind: "same" | "changed" | "removed" | "added"; before: string | null; after: string | null };

/** The steps as rows: removed units beside the added ones that took their place. */
export function rows(steps: Step<string>[]): Row[] {
  const out: Row[] = [];
  let gone: string[] = [];
  let come: string[] = [];
  const flush = () => {
    for (let k = 0; k < Math.max(gone.length, come.length); k += 1) {
      const before = gone[k] ?? null;
      const after = come[k] ?? null;
      out.push({ kind: before === null ? "added" : after === null ? "removed" : "changed", before, after });
    }
    gone = [];
    come = [];
  };
  for (const step of steps) {
    if (step.kind === "same") {
      flush();
      out.push({ kind: "same", before: step.a, after: step.b });
    } else if (step.kind === "del") gone.push(step.a);
    else come.push(step.b);
  }
  flush();
  return out;
}

/** A text's lines; a last line break makes no empty line of its own. */
export function linesOf(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines;
}

/**
 * A Markdown text's paragraphs: runs of lines between blank ones, a fenced code block kept whole
 * with any blank lines inside it.
 */
export function blocksOf(text: string): string[] {
  const blocks: string[] = [];
  let open: string[] = [];
  let fence: string | null = null;
  const close = () => {
    if (open.length > 0) blocks.push(open.join("\n"));
    open = [];
  };
  for (const line of linesOf(text)) {
    const marker = /^\s{0,3}(`{3,}|~{3,})/.exec(line)?.[1] ?? null;
    if (fence === null && marker !== null) fence = marker;
    else if (fence !== null && marker !== null && marker[0] === fence[0] && marker.length >= fence.length) {
      open.push(line);
      fence = null;
      continue;
    }
    if (fence === null && line.trim() === "") close();
    else open.push(line);
  }
  close();
  return blocks;
}

/** A line's words, the spaces and the marks between them, each a unit of the word diff. */
export function wordsOf(line: string): string[] {
  return line.match(/\s+|[\p{L}\p{N}_]+|[^\s\p{L}\p{N}_]/gu) ?? [];
}

/** A run of a changed line's text, marked when it is not in the other side. */
export type Piece = { text: string; changed: boolean };

/** Two changed lines as pieces, each side's words not in the other marked. */
export function changedWords(before: string, after: string): { before: Piece[]; after: Piece[] } {
  const steps = diff(wordsOf(before), wordsOf(after));
  const side = (keep: "a" | "b") => {
    const pieces: Piece[] = [];
    for (const step of steps) {
      let text: string;
      if (step.kind === "same") text = step[keep];
      else if (keep === "a" && step.kind === "del") text = step.a;
      else if (keep === "b" && step.kind === "add") text = step.b;
      else continue;
      const changed = step.kind !== "same";
      const last = pieces[pieces.length - 1];
      if (last && last.changed === changed) last.text += text;
      else pieces.push({ text, changed });
    }
    return pieces;
  };
  return { before: side("a"), after: side("b") };
}

/** A run of a text, from its first character's offset to past its last. */
export type Range = readonly [number, number];

/**
 * Two changed paragraphs' changed runs, each side's by offset in its own text, trimmed of the
 * spaces at their ends, and the share of their words (letters and digits) that changed (item
 * 199): the Formatted view marks the runs inside the rendered Markdown, or, past one half, shows
 * the paragraph whole.
 */
export function changedRanges(before: string, after: string): { before: Range[]; after: Range[]; share: number } {
  const steps = diff(wordsOf(before), wordsOf(after));
  const isWord = (unit: string) => /[\p{L}\p{N}]/u.test(unit);
  let words = 0;
  let changedWords = 0;
  const side = (keep: "a" | "b", text: string) => {
    const ranges: [number, number][] = [];
    let at = 0;
    for (const step of steps) {
      let unit: string;
      if (step.kind === "same") unit = step[keep];
      else if (keep === "a" && step.kind === "del") unit = step.a;
      else if (keep === "b" && step.kind === "add") unit = step.b;
      else continue;
      if (isWord(unit)) {
        words += 1;
        if (step.kind !== "same") changedWords += 1;
      }
      if (step.kind !== "same") {
        const last = ranges[ranges.length - 1];
        if (last && last[1] === at) last[1] = at + unit.length;
        else ranges.push([at, at + unit.length]);
      }
      at += unit.length;
    }
    const trimmed: Range[] = [];
    for (const [s, e] of ranges) {
      let start = s;
      let end = e;
      while (start < end && /\s/.test(text[start]!)) start += 1;
      while (end > start && /\s/.test(text[end - 1]!)) end -= 1;
      if (start >= end) continue;
      // Runs only spaces apart are one: "Code review section", not three marks.
      const last = trimmed[trimmed.length - 1];
      if (last && /^\s*$/.test(text.slice(last[1], start))) trimmed[trimmed.length - 1] = [last[0], end];
      else trimmed.push([start, end]);
    }
    return trimmed;
  };
  const a = side("a", before);
  const b = side("b", after);
  return { before: a, after: b, share: words === 0 ? 0 : changedWords / words };
}

/** Rows the reader is shown, unchanged runs beyond `context` rows of a change folded away. */
export type Shown = { kind: "row"; row: Row; at: number } | { kind: "fold"; count: number; at: number };

/** Folds each run of unchanged rows longer than `context` rows on each side of a change. */
export function folded(all: Row[], context: number, open: ReadonlySet<number>): Shown[] {
  const shown: Shown[] = [];
  let k = 0;
  while (k < all.length) {
    if (all[k]!.kind !== "same") {
      shown.push({ kind: "row", row: all[k]!, at: k });
      k += 1;
      continue;
    }
    let end = k;
    while (end < all.length && all[end]!.kind === "same") end += 1;
    const keepBefore = k === 0 ? 0 : context;
    const keepAfter = end === all.length ? 0 : context;
    if (end - k > keepBefore + keepAfter + 1 && !open.has(k)) {
      for (let r = k; r < k + keepBefore; r += 1) shown.push({ kind: "row", row: all[r]!, at: r });
      shown.push({ kind: "fold", count: end - k - keepBefore - keepAfter, at: k });
      for (let r = end - keepAfter; r < end; r += 1) shown.push({ kind: "row", row: all[r]!, at: r });
    } else {
      for (let r = k; r < end; r += 1) shown.push({ kind: "row", row: all[r]!, at: r });
    }
    k = end;
  }
  return shown;
}
