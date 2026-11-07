// The fake shell's terminals: a toy shell that echoes what is typed and shows a prompt after each
// line, enough for the UI tests and the browser preview. `exit` ends it with code 0, `exit N`
// with N; End ends it with code 127, a stand-in (portable-pty's Windows killer makes it 1).

import type { ShellChoice, TerminalInfo } from "./generated/core";
import type { TerminalOutput, Unsubscribe } from "./ipc";

/** The shells the fake finds (item 243), the default first, and each one's program. */
export const FAKE_SHELLS: ShellChoice[] = [
  { id: "pwsh", label: "PowerShell 7" },
  { id: "powershell", label: "Windows PowerShell" },
  { id: "bash", label: "Git Bash" },
  { id: "cmd", label: "Command Prompt" },
];
const PROGRAMS: Record<string, string> = { pwsh: "pwsh.exe", powershell: "powershell.exe", bash: "bash.exe", cmd: "cmd.exe" };

/** A terminal's key and its name in the call log: `project` for tab 0, as before tabs (item 233). */
const at = (project: string, tab: number) => (tab === 0 ? project : `${project}#${tab}`);

export type FakeTerminals = {
  terminalStart(project: string, tab: number, shell: string | null, cwd: string, cols: number, rows: number, output: TerminalOutput): Promise<void>;
  terminalShells(): Promise<ShellChoice[]>;
  terminalAttach(project: string, tab: number, output: TerminalOutput): Promise<number>;
  terminalWrite(project: string, tab: number, data: string): Promise<void>;
  terminalRun(project: string, tab: number, data: string): Promise<void>;
  terminalResize(project: string, tab: number, cols: number, rows: number): Promise<void>;
  terminalEnd(project: string, tab: number): Promise<void>;
  terminalClose(project: string, tab: number): Promise<void>;
  terminalBusy(project: string, tab: number): Promise<boolean>;
  /** The tabs whose shell runs a command, by `project#tab` (`project` for tab 0), for terminalBusy. */
  busy: Set<string>;
  terminals(): Promise<TerminalInfo[]>;
  onTerminalState(handler: (info: TerminalInfo) => void): Promise<Unsubscribe>;
  /** Writes wait here until `release` while set (tests of the order of input). */
  hold: boolean;
  release(): void;
  /** Prints into a terminal as its shell would. */
  print(project: string, text: string, tab?: number): void;
  /** Ends a terminal as its shell exiting with `code` would. */
  exit(project: string, code: number | null, tab?: number): void;
  /** A terminal the shell runs from before the page loaded (a reload), with what it kept. */
  seed(project: string, kept: string, tab?: number): void;
};

type Term = {
  info: TerminalInfo;
  output: TerminalOutput | null;
  kept: string;
  line: string;
  cwd: string;
};

const encoder = new TextEncoder();

export function createFakeTerminals(options: { calls: string[]; listenGate?: Promise<void> }): FakeTerminals {
  const { calls } = options;
  const terms = new Map<string, Term>();
  const handlers = new Set<(info: TerminalInfo) => void>();
  let held: (() => void)[] = [];

  function emit(term: Term) {
    const info = structuredClone(term.info);
    handlers.forEach((h) => h(info));
  }

  function out(term: Term, text: string) {
    term.kept += text;
    term.output?.(encoder.encode(text));
  }

  function prompt(term: Term) {
    out(term, `PS ${term.cwd}> `);
  }

  function end(term: Term, code: number | null) {
    term.info = { ...term.info, state: { kind: "exited", code } };
    emit(term);
  }

  function running(project: string, tab = 0): Term {
    const term = terms.get(at(project, tab));
    if (!term) throw "this project has no terminal";
    if (term.info.state.kind !== "running") throw "the terminal has ended";
    return term;
  }

  const fake: FakeTerminals = {
    hold: false,
    async terminalStart(project, tab, shell, cwd, cols, rows, output) {
      calls.push(`terminalStart ${at(project, tab)}${shell === null ? "" : ` ${shell}`} ${cwd} ${cols}x${rows}`);
      if (terms.get(at(project, tab))?.info.state.kind === "running") throw "this terminal already runs";
      const term: Term = {
        info: { project, tab, shell: PROGRAMS[shell ?? "pwsh"] ?? "pwsh.exe", shellId: shell ?? "pwsh", state: { kind: "running" } },
        output,
        kept: "",
        line: "",
        cwd,
      };
      terms.set(at(project, tab), term);
      emit(term);
      prompt(term);
    },
    async terminalShells() {
      return FAKE_SHELLS;
    },
    async terminalAttach(project, tab, output) {
      calls.push(`terminalAttach ${at(project, tab)}`);
      const term = terms.get(at(project, tab));
      if (!term) throw "this project has no terminal";
      term.output = output;
      const kept = encoder.encode(term.kept);
      if (kept.length > 0) output(kept);
      return kept.length;
    },
    async terminalRun(project, tab, data) {
      calls.push(`terminalRun ${at(project, tab)} ${JSON.stringify(data)}`);
      const term = running(project, tab);
      out(term, "\b \b".repeat(term.line.length));
      term.line = "";
      await fake.terminalWrite(project, tab, data);
    },
    async terminalWrite(project, tab, data) {
      calls.push(`terminalWrite ${at(project, tab)} ${JSON.stringify(data)}`);
      if (fake.hold) await new Promise<void>((resolve) => held.push(resolve));
      const term = running(project, tab);
      for (const ch of data) {
        if (ch === "\r") {
          out(term, "\r\n");
          const line = term.line.trim();
          term.line = "";
          const exit = /^exit(?:\s+(\d+))?$/.exec(line);
          if (exit) {
            end(term, exit[1] === undefined ? 0 : Number(exit[1]));
            return;
          }
          prompt(term);
        } else if (ch === "\x7f") {
          if (term.line) {
            term.line = term.line.slice(0, -1);
            out(term, "\b \b");
          }
        } else if (ch >= " ") {
          term.line += ch;
          out(term, ch);
        }
      }
    },
    async terminalResize(project, tab, cols, rows) {
      calls.push(`terminalResize ${at(project, tab)} ${cols}x${rows}`);
      running(project, tab);
    },
    async terminalEnd(project, tab) {
      calls.push(`terminalEnd ${at(project, tab)}`);
      const term = terms.get(at(project, tab));
      if (!term) throw "this project has no terminal";
      if (term.info.state.kind === "running") end(term, 127);
    },
    async terminalClose(project, tab) {
      calls.push(`terminalClose ${at(project, tab)}`);
      const term = terms.get(at(project, tab));
      if (!term) return;
      if (term.info.state.kind === "running") end(term, 127);
      terms.delete(at(project, tab));
    },
    async terminalBusy(project, tab) {
      calls.push(`terminalBusy ${at(project, tab)}`);
      return terms.get(at(project, tab))?.info.state.kind === "running" && fake.busy.has(at(project, tab));
    },
    busy: new Set(),
    async terminals() {
      calls.push("terminals");
      return [...terms.values()].map((t) => structuredClone(t.info));
    },
    async onTerminalState(handler) {
      await options.listenGate;
      const entry = (info: TerminalInfo) => handler(info);
      handlers.add(entry);
      return () => {
        handlers.delete(entry);
      };
    },
    release() {
      const waiting = held;
      held = [];
      waiting.forEach((resolve) => resolve());
    },
    print(project, text, tab = 0) {
      out(running(project, tab), text);
    },
    exit(project, code, tab = 0) {
      end(running(project, tab), code);
    },
    seed(project, kept, tab = 0) {
      terms.set(at(project, tab), {
        info: { project, tab, shell: "pwsh.exe", shellId: "pwsh", state: { kind: "running" } },
        output: null,
        kept,
        line: "",
        cwd: project,
      });
    },
  };
  return fake;
}
