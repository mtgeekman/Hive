// Phase 7b.33: a Code Mode session (Claude Code 2.1.323 on). A script's call is one row: its
// description, then, open, its code, its output and the tool calls it made. A session that ran in
// Code Mode resumes only in a terminal with Code Mode on, so its banner offers that and the
// composer does not send.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { codeModeResume } from "./chat/ChatView";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, SessionPage, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const source = (offset: number) => ({ offset, len: 10, block: 0 });
const preview = (text: string, offset: number) => ({ text, fullLen: text.length, source: source(offset) });

function call(id: string, name: string, extra: Partial<ToolCall>): ToolCall {
  return {
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-11-16T20:04:27.962Z",
    input: preview("{}", 1),
    result: null,
    reports: [],
    ...extra,
  };
}

const outcome = (text: string, isError = false): NonNullable<ToolCall["result"]> => ({
  text: preview(text, 500),
  isError,
  images: [],
  time: "2026-11-16T20:04:28.800Z",
  detail: null,
  launched: false,
  task: null,
});

const CODE = "const t = await file('E:/p/settings.json').text();\n({ len: t.length })";

function scriptReply(isError = false): Item {
  const script: ReplyBlock = {
    kind: "tool",
    ...call("toolu_repl1", "REPL", {
      subject: "Read settings.json and find the error",
      result: outcome("{ len: 779 }", isError),
      script: {
        code: CODE,
        codeCut: false,
        calls: [
          call("repl_read1", "Read", { subject: "E:/p/settings.json", result: outcome("{}") }),
          call("repl_ls1", "Bash", { subject: "ls -la E:/p", result: outcome("settings.json") }),
        ],
      },
    }),
  };
  return { id: "reply:a", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: "claude-fable-5-2", apiError: null, blocks: [script] } };
}

/** Opens atlas's latest session on a page of exactly `items`; it is live in another window when
 * `elsewhere`, as the fake has it, and otherwise has no process. */
async function openWith(items: Item[], codeMode = false, elsewhere = false) {
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  const facts = fake.facts.bind(fake);
  fake.facts = async (s) => ({ ...(await facts(s)), codeMode });
  render(<App />);
  if (!elsewhere) {
    const where = fake.whereabouts.bind(fake);
    fake.whereabouts = async (s) => (s === "atlas-s0" ? { kind: "notLive" } : where(s));
  }
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
}

describe("a Code Mode script's row", () => {
  test("shows its description and how many tool calls it made, and opens to its code, output and calls", async () => {
    await openWith([scriptReply()]);
    const head = await screen.findByRole("button", { name: /Script Read settings\.json and find the error/ });
    expect(head.textContent).toContain("2 tool calls");
    expect(screen.queryByText("{ len: 779 }")).toBeNull();
    fireEvent.click(head);
    expect(await screen.findByText("{ len: 779 }")).toBeTruthy();
    expect(document.querySelector(".tool.script .code-block, .tool.script pre")?.textContent).toContain("await file(");
    const inner = screen.getByRole("group", { name: "The script's tool calls" });
    expect(within(inner).getByText("E:/p/settings.json")).toBeTruthy();
    expect(within(inner).getByText("ls -la E:/p")).toBeTruthy();
  });

  test("a script that failed shows it, and opens by itself", async () => {
    await openWith([scriptReply(true)]);
    const head = await screen.findByRole("button", { name: /Script Read settings\.json/ });
    expect(head.textContent).toContain("failed");
    expect(head.getAttribute("aria-expanded")).toBe("true");
  });
});

describe("a session that ran in Code Mode", () => {
  test("offers to resume it in the terminal with Code Mode on, and the composer does not send", async () => {
    await openWith([scriptReply()], true);
    const banner = await screen.findByText(/only a terminal with Code Mode on can resume/);
    fireEvent.click(within(banner.closest(".read-only-banner") as HTMLElement).getByRole("button", { name: "Resume in the terminal" }));
    await waitFor(() => expect(useHive.getState().terminalRun?.data).toBe(`${codeModeResume("atlas-s0")}\r`));
    expect(useHive.getState().terminalRun?.project).toBe(useHive.getState().view.kind === "session" ? (useHive.getState().view as { project: string }).project : "");
    const box = screen.getByRole("textbox", { name: /message/i }) as HTMLTextAreaElement;
    expect(box.disabled).toBe(true);
  });

  test("live in another window, it offers neither a fork nor a resume", async () => {
    await openWith([scriptReply()], true, true);
    expect(await screen.findByText(/live in another window, in Code Mode/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Fork into Hive" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Resume in the terminal" })).toBeNull();
  });

  test("the resume line turns Code Mode on for that one command", () => {
    expect(codeModeResume("s-1")).toBe('$env:CLAUDE_CODE_EXPERIMENTAL_CODE_MODE = "1"; claude --resume s-1');
  });

  test("a session not in Code Mode keeps the usual banner and sends", async () => {
    await openWith([scriptReply()], false);
    expect(await screen.findByText(/sending a message resumes the session/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Resume in the terminal" })).toBeNull();
    const box = screen.getByRole("textbox", { name: /message/i }) as HTMLTextAreaElement;
    expect(box.disabled).toBe(false);
  });
});
