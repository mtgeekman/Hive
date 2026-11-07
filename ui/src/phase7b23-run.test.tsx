// Phase 7b.23, item 232: Run on a code block with no label, or labelled text, when every line is
// a command (a program on PATH, a built-in, a cmdlet, or ./).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Markdown } from "./chat/Markdown";
import { looksLikeCommand, missesProgram, plainBlockRuns } from "./chat/runLines";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { forgetPrograms, useHive } from "./store";

const PROJECT = "E:\\p";
const fence = (language: string, body: string) => "```" + language + "\n" + body + "\n```\n";
const show = (text: string) => render(<Markdown text={text} runIn={PROJECT} />);
const lineButtons = () => screen.queryAllByRole("button", { name: /^Type in the terminal/ });
const PATH = new Set(["git", "cargo", "python", "npm"]);
let fake: Fake;

beforeEach(() => {
  forgetPrograms();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  act(() => useHive.setState({ programs: null, terminalRun: null, dockOpen: false }));
});

afterEach(() => cleanup());

describe("what a plain block's line must be", () => {
  test("a program on PATH, a built-in, a cmdlet or ./ starts a command", () => {
    for (const line of ["git push origin main", "  cargo test --workspace", "cd ui", "ls", "Get-ChildItem -Recurse", "./build.ps1", ".\\gradlew build", "npm.cmd ci", "git.exe status"]) {
      expect(looksLikeCommand(line, PATH), line).toBe(true);
    }
  });

  test("a sentence, a capital, an unknown word or a path does not", () => {
    for (const line of ["Git push origin main", "The build failed.", "rustc --version", "C:\\tools\\x.exe", "git: not found", "Cd ui", "- git push", "$ git push"]) {
      expect(looksLikeCommand(line, PATH), line).toBe(false);
    }
  });

  test("every line not blank must be one, and a block needs a line", () => {
    expect(plainBlockRuns(["git push origin main", "", "git push origin v0.8.0"], PATH)).toBe(true);
    expect(plainBlockRuns(["git push origin main", "then wait for the pipeline"], PATH)).toBe(false);
    expect(plainBlockRuns(["", "  "], PATH)).toBe(false);
    expect(plainBlockRuns(["git push\u200b"], PATH)).toBe(false);
  });

  test("a lowercase name not on PATH is a miss; a built-in, a cmdlet and a capital are not", () => {
    expect(missesProgram(["rustc --version"], PATH)).toBe(true);
    expect(missesProgram(["cd ui", "Get-Item x", "The end"], PATH)).toBe(false);
  });
});

describe("a plain block in a reply", () => {
  test("7b.23 review finding 7: a miss within the first minute asks again once the minute is up", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const asked = () => fake.calls.filter((c) => c.startsWith("pathPrograms"));
      show(fence("", "rustc --version"));
      await vi.waitFor(() => expect(useHive.getState().programs).not.toBeNull());
      expect(asked()).toEqual(["pathPrograms false"]);
      fake.programs.push("rustc");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(61_000);
      });
      await vi.waitFor(() => expect(lineButtons()).toHaveLength(1));
      expect(asked()).toEqual(["pathPrograms false", "pathPrograms true"]);
    } finally {
      vi.useRealTimers();
    }
  });

  test("re-review RR1: a miss that stays a miss asks once more, not every minute", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const asked = () => fake.calls.filter((c) => c.startsWith("pathPrograms"));
      show(fence("", "rustc --version"));
      await vi.waitFor(() => expect(useHive.getState().programs).not.toBeNull());
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5 * 61_000);
      });
      expect(asked()).toEqual(["pathPrograms false", "pathPrograms true"]);
    } finally {
      vi.useRealTimers();
    }
  });

  test("a read of PATH that failed is tried again a minute on", async () => {
    const asked = () => fake.calls.filter((c) => c.startsWith("pathPrograms"));
    const read = fake.pathPrograms.bind(fake);
    let fail = true;
    fake.pathPrograms = async (missed) => {
      const names = await read(missed);
      if (fail) throw "cannot list PATH";
      return names;
    };
    const start = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(start);
    try {
      show(fence("", "git status")).unmount();
      await waitFor(() => expect(asked()).toHaveLength(1));
      fail = false;
      clock.mockReturnValue(start + 61_000);
      show(fence("", "git status"));
      await waitFor(() => expect(lineButtons()).toHaveLength(1));
      expect(asked()).toEqual(["pathPrograms false", "pathPrograms false"]);
    } finally {
      clock.mockRestore();
    }
  });

  test("of commands gets Run on each line and Run all", async () => {
    show(fence("", "git push origin main\ngit push origin v0.8.0"));
    await waitFor(() => expect(lineButtons()).toHaveLength(2));
    expect(screen.getByRole("button", { name: "Run all" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Type in the terminal: git push origin main" }));
    expect(useHive.getState().terminalRun?.data).toBe("git push origin main");
    expect(fake.calls.filter((c) => c.startsWith("pathPrograms"))).toEqual(["pathPrograms false"]);
  });

  test("labelled text does too, and prose does not", async () => {
    show(fence("text", "cargo test") + fence("", "The tests passed.\ncargo test"));
    await waitFor(() => expect(lineButtons()).toHaveLength(1));
  });

  test("a word not on PATH asks for PATH again, at most once a minute, and a program added since gets Run", async () => {
    const asked = () => fake.calls.filter((c) => c.startsWith("pathPrograms"));
    const start = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(start);
    try {
      const { unmount } = show(fence("", "rustc --version"));
      await waitFor(() => expect(useHive.getState().programs).not.toBeNull());
      expect(lineButtons()).toHaveLength(0);
      unmount();
      fake.programs.push("rustc");
      // Within the minute, a miss does not ask.
      clock.mockReturnValue(start + 59_000);
      show(fence("", "rustc --version")).unmount();
      expect(asked()).toEqual(["pathPrograms false"]);
      clock.mockReturnValue(start + 61_000);
      show(fence("", "rustc --version"));
      await waitFor(() => expect(lineButtons()).toHaveLength(1));
      expect(asked()).toEqual(["pathPrograms false", "pathPrograms true"]);
    } finally {
      clock.mockRestore();
    }
  });
});
