// What of a reply's code block Run may type in the project's terminal (item 152). The text is the
// model's and has been through none of the CLI's permission rules, so a line's Run only types it
// and the user presses Enter; the block's Run presses Enter for every line, after asking.

/** Labels that name a shell. `console` is left out: it mixes prompts with output, which are not
 * lines to type. A block with no label is not taken for one (item 186, the user's report): it is
 * as often prose or output, and every line of it would have a Run. Since item 232 one gets Run
 * when every line is a command (`plainBlockRuns`). */
const SHELLS = new Set(["bash", "sh", "shell", "zsh", "powershell", "pwsh", "ps1", "cmd", "bat", "batch"]);

export function isShellBlock(language: string | null): boolean {
  return language !== null && SHELLS.has(language);
}

/** A block labelled as plain text, or not at all: Run only when its lines are commands (item 232). */
export function isPlainBlock(language: string | null): boolean {
  return language === null || language === "text" || language === "txt" || language === "plaintext";
}

/** PowerShell's aliases and built-ins, which are no program on PATH (decided 2026-11-06). */
const BUILTINS = new Set(["cd", "ls", "dir", "cat", "type", "echo", "cls", "pwd", "rm", "del", "cp", "copy", "mv", "move", "mkdir", "md", "pushd", "popd", "set", "exit"]);

/** A cmdlet's name, `Get-ChildItem`: the one first word that may start with a capital. */
const VERB_NOUN = /^[A-Z][a-z]+-[A-Z][A-Za-z]+$/;

/** A program's name as a line starts with it: lowercase first, then letters, digits, `.`, `_`, `+` or `-`. */
const NAME = /^[a-z][\w.+-]*$/;

/** A program's ending on Windows, which PATH's names are kept without. */
const ENDING = /\.(exe|cmd|bat|ps1|com)$/;

const firstWord = (line: string) => line.trim().split(/\s+/, 1)[0]!;

/**
 * Whether a plain block's line looks like a command (item 232): it starts with a program on PATH
 * (`programs`, lowercase without their endings), a built-in, a cmdlet's Verb-Noun name, or `./` or
 * `.\`, and, but for a cmdlet, with a lowercase letter, so a sentence never passes. A lowercase
 * line that starts with a program's name ("python is slow here") does: the known cost.
 */
export function looksLikeCommand(line: string, programs: ReadonlySet<string>): boolean {
  const word = firstWord(line);
  if (/^\.[\\/]./.test(word) || VERB_NOUN.test(word)) return true;
  // PATH's names and the built-ins are lowercase, so a word with a capital is none of them.
  const name = word.replace(ENDING, "");
  return BUILTINS.has(name) || programs.has(name);
}

/** Whether a plain block gets Run: it has a line, every line not blank is a command, and every line can be seen. */
export function plainBlockRuns(lines: string[], programs: ReadonlySet<string>): boolean {
  const filled = lines.filter((l) => l.trim() !== "");
  return filled.length > 0 && filled.every((l) => looksLikeCommand(l, programs)) && !lines.some(hasUnseen);
}

/** Whether a line starts with a name shaped like a program's that is not among `programs`: PATH may have one since. */
export function missesProgram(lines: string[], programs: ReadonlySet<string>): boolean {
  return lines.some((l) => {
    const word = firstWord(l);
    return NAME.test(word) && !BUILTINS.has(word.replace(ENDING, "")) && !programs.has(word.replace(ENDING, ""));
  });
}

/**
 * The first character the eye cannot check, as core's `first_unseen` in `notes.rs` judges a
 * proposed command, so what is typed is what is seen: a control, format, line or paragraph
 * separator or other default-ignorable character, or an emoji's presentation selector that does
 * not follow a character shown. The UI needs the answer as it draws, so this is a copy; the two
 * lists of test characters are the same.
 */
const UNSEEN = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/u;
const SELECTOR = /[\u{FE0E}\u{FE0F}]/u;

function unseen(c: string): boolean {
  return !SELECTOR.test(c) && UNSEEN.test(c);
}

export function hasUnseen(line: string): boolean {
  let before: string | null = null;
  for (const c of line) {
    if (unseen(c) || (SELECTOR.test(c) && (before === null || SELECTOR.test(before)))) return true;
    before = c;
  }
  return false;
}

/** A block's lines, with the blank lines at its end left out. */
export function linesOf(code: string): string[] {
  const lines = code.split(/\r?\n/);
  while (lines.length > 0 && lines[lines.length - 1]!.trim() === "") lines.pop();
  return lines;
}

/** Whether a line gets a Run: it holds a command to type and nothing the eye cannot check. */
export function lineRuns(line: string): boolean {
  const text = line.trim();
  return text !== "" && !text.startsWith("#") && !text.startsWith("//") && !hasUnseen(line);
}

/**
 * Whether the block gets a Run for all of it: more than one line would run, and every line can be
 * seen, comments and blank lines too, since all of them are typed, so a here-string or a
 * continued command stays as written.
 */
export function blockRuns(lines: string[]): boolean {
  return lines.filter(lineRuns).length > 1 && !lines.some(hasUnseen);
}
