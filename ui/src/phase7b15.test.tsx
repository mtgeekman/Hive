// Phase 7b.15. Item 146: a `!` command run in the CLI is one row, and Up does not bring it back.
// Item 147: Run on a proposed command's card types the line and never presses Enter.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ItemRow } from "./chat/ItemRow";
import { history } from "./chat/live";
import { ProposalRow } from "./chat/LiveRows";
import type { Item, Preview, ProjectCommand, ProposalCard, Proposed } from "./generated/core";
import { type Ipc, setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();

beforeEach(() => useHive.setState(initial, true));
afterEach(() => cleanup());

const preview = (text: string): Preview => ({ text, fullLen: text.length, source: { offset: 0, len: 1, block: 0 } });
const command = (name: string, args: string, output: string | null, errors: string | null): Item => ({
  id: `command:${name}${args}`,
  pos: 0,
  time: null,
  abandoned: false,
  body: {
    kind: "command",
    name,
    args,
    output: output === null ? null : preview(output),
    errors: errors === null ? null : preview(errors),
    source: null,
  },
});

describe("a ! command (item 146)", () => {
  test("shows its line and its output, with stderr told from stdout", () => {
    const { container } = render(<ItemRow session="s" root={null} item={command("!", "git push", "main -> main", "Exit code 1")} />);
    expect(screen.getByText("! git push")).toBeTruthy();
    const [out, errors] = [...container.querySelectorAll(".command-output")];
    expect(out?.textContent).toBe("main -> main");
    expect(out?.classList.contains("failed")).toBe(false);
    expect(errors?.textContent).toBe("Exit code 1");
    expect(errors?.classList.contains("failed")).toBe(true);
  });

  test("output past its preview says so, and shows whole on request (review 2)", async () => {
    const text = "x".repeat(10);
    const cut = { text, fullLen: 5000, source: { offset: 9, len: 1, block: 0 } };
    useHive.setState({ payloads: {} });
    setIpc({ payload: async () => ({ kind: "text", text: "the whole of it" }) } as unknown as Ipc);
    const item = command("!", "git log", null, null);
    if (item.body.kind === "command") item.body.output = cut;
    const { container } = render(<ItemRow session="s" root={null} item={item} />);
    expect(container.querySelector(".command-output")?.textContent).toBe(text);
    fireEvent.click(screen.getByRole("button", { name: "Show all of it (5,000 bytes)" }));
    await waitFor(() => expect(container.querySelector(".command-output")?.textContent).toBe("the whole of it"));
    expect(screen.queryByRole("button", { name: /Show all/ })).toBeNull();
  });

  test("output that is whole offers nothing more", () => {
    render(<ItemRow session="s" root={null} item={command("!", "ls", "short", null)} />);
    expect(screen.queryByRole("button", { name: /Show all/ })).toBeNull();
  });

  test("Up leaves it out, and keeps a slash command", () => {
    const items = [command("/model", "haiku", null, null), command("!", "git push", null, null)];
    expect(history(items, undefined)).toEqual(["/model haiku"]);
  });
});

describe("Run on a proposed command's card (item 147)", () => {
  const was: ProjectCommand = { name: "test", command: "cargo test", description: "" };
  const after: ProjectCommand = { name: "test", command: "cargo test --workspace", description: "" };
  const card = (change: Proposed): ProposalCard => ({ requestId: "r1", project: "E:\\p", change, summary: null, sinceMs: 0 });
  const show = (change: Proposed) => render(<ProposalRow session="s" card={card(change)} />);

  test("types the proposed line without Enter, whatever the project's switch says, and the card stays", () => {
    useHive.setState({ notes: { "E:\\p": { text: "", link: null, commands: [], pressEnter: true, repo: null } } });
    show({ kind: "command", name: "test", before: was, after });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    const run = useHive.getState().terminalRun;
    expect(run?.project).toBe("E:\\p");
    expect(run?.data).toBe("cargo test --workspace");
    expect(useHive.getState().dockOpen).toBe(true);
    expect(screen.getByRole("button", { name: "Accept" })).toBeTruthy();
  });

  test("a second click types nothing more: the line would run on from the first (review 8)", () => {
    show({ kind: "command", name: "test", before: was, after });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    const first = useHive.getState().terminalRun?.serial;
    const typed = screen.getByRole("button", { name: "Typed" }) as HTMLButtonElement;
    expect(typed.disabled).toBe(true);
    fireEvent.click(typed);
    expect(useHive.getState().terminalRun?.serial).toBe(first);
  });

  test("once outlasts the row, and a shell that did not start gives it back (re-review 1)", () => {
    const { unmount } = show({ kind: "command", name: "test", before: was, after });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    unmount();
    show({ kind: "command", name: "test", before: was, after });
    expect((screen.getByRole("button", { name: "Typed" }) as HTMLButtonElement).disabled).toBe(true);
    act(() => useHive.getState().runFailed(useHive.getState().terminalRun!.serial));
    expect((screen.getByRole("button", { name: "Run" }) as HTMLButtonElement).disabled).toBe(false);
    expect(useHive.getState().terminalRun).toBeNull();
  });

  test("a run replaced before it was typed gives its card's Run back (third round 3)", () => {
    show({ kind: "command", name: "test", before: was, after });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    act(() => useHive.getState().runCard("E:\\p", "other line", "r2"));
    expect(screen.getByRole("button", { name: "Run" })).toBeTruthy();
    expect(useHive.getState().typedCards).toEqual({ r2: true });
    act(() => useHive.getState().runCommand("E:\\p", "from the dialog", true));
    expect(useHive.getState().typedCards).toEqual({});
  });

  test("a run already typed keeps its card's Typed when another follows", () => {
    show({ kind: "command", name: "test", before: was, after });
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    act(() => useHive.getState().runDone(useHive.getState().terminalRun!.serial));
    act(() => useHive.getState().runCard("E:\\p", "other line", "r2"));
    expect(screen.getByRole("button", { name: "Typed" })).toBeTruthy();
  });

  test("a new command has it, and a removal, the notes and the link do not", () => {
    const has = (change: Proposed) => {
      const { unmount } = show(change);
      const found = screen.queryByRole("button", { name: "Run" }) !== null;
      unmount();
      return found;
    };
    expect(has({ kind: "command", name: "test", before: null, after })).toBe(true);
    expect(has({ kind: "command", name: "test", before: was, after: null })).toBe(false);
    expect(has({ kind: "notes", before: "", after: "cargo test" })).toBe(false);
    expect(has({ kind: "link", before: null, after: "https://wiki.hive.localhost/p" })).toBe(false);
  });
});
