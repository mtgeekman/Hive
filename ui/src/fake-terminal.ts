// The fake shell's terminals: a toy shell that echoes what is typed and shows a prompt after each
// line, enough for the UI tests and the browser preview. `exit` ends it with code 0, `exit N`
// with N; End ends it with code 127, a stand-in (portable-pty's Windows killer makes it 1).

import type { TerminalInfo } from "./generated/core";
import type { TerminalOutput, Unsubscribe } from "./ipc";

export type FakeTerminals = {
  terminalStart(project: string, cwd: string, cols: number, rows: number, output: TerminalOutput): Promise<void>;
  terminalAttach(project: string, output: TerminalOutput): Promise<number>;
  terminalWrite(project: string, data: string): Promise<void>;
  terminalRun(project: string, data: string): Promise<void>;
  terminalResize(project: string, cols: number, rows: number): Promise<void>;
  terminalEnd(project: string): Promise<void>;
  terminals(): Promise<TerminalInfo[]>;
  onTerminalState(handler: (info: TerminalInfo) => void): Promise<Unsubscribe>;
  /** Writes wait here until `release` while set (tests of the order of input). */
  hold: boolean;
  release(): void;
  /** Prints into a terminal as its shell would. */
  print(project: string, text: string): void;
  /** Ends a terminal as its shell exiting with `code` would. */
  exit(project: string, code: number | null): void;
  /** A terminal the shell runs from before the page loaded (a reload), with what it kept. */
  seed(project: string, kept: string): void;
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

  function running(project: string): Term {
    const term = terms.get(project);
    if (!term) throw "this project has no terminal";
    if (term.info.state.kind !== "running") throw "the terminal has ended";
    return term;
  }

  const fake: FakeTerminals = {
    hold: false,
    async terminalStart(project, cwd, cols, rows, output) {
      calls.push(`terminalStart ${project} ${cwd} ${cols}x${rows}`);
      if (terms.get(project)?.info.state.kind === "running") throw "a terminal already runs in this project";
      const term: Term = {
        info: { project, shell: "pwsh.exe", state: { kind: "running" } },
        output,
        kept: "",
        line: "",
        cwd,
      };
      terms.set(project, term);
      emit(term);
      prompt(term);
    },
    async terminalAttach(project, output) {
      calls.push(`terminalAttach ${project}`);
      const term = terms.get(project);
      if (!term) throw "this project has no terminal";
      term.output = output;
      const kept = encoder.encode(term.kept);
      if (kept.length > 0) output(kept);
      return kept.length;
    },
    async terminalRun(project, data) {
      calls.push(`terminalRun ${project} ${JSON.stringify(data)}`);
      const term = running(project);
      for (const _ of term.line) out(term, "\b \b");
      term.line = "";
      await fake.terminalWrite(project, data);
    },
    async terminalWrite(project, data) {
      calls.push(`terminalWrite ${project} ${JSON.stringify(data)}`);
      if (fake.hold) await new Promise<void>((resolve) => held.push(resolve));
      const term = running(project);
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
    async terminalResize(project, cols, rows) {
      calls.push(`terminalResize ${project} ${cols}x${rows}`);
      running(project);
    },
    async terminalEnd(project) {
      calls.push(`terminalEnd ${project}`);
      const term = terms.get(project);
      if (!term) throw "this project has no terminal";
      if (term.info.state.kind === "running") end(term, 127);
    },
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
    print(project, text) {
      out(running(project), text);
    },
    exit(project, code) {
      end(running(project), code);
    },
    seed(project, kept) {
      terms.set(project, {
        info: { project, shell: "pwsh.exe", state: { kind: "running" } },
        output: null,
        kept,
        line: "",
        cwd: project,
      });
    },
  };
  return fake;
}
