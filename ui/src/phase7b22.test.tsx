// Phase 7b.22: each test names the item it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { type Attached, forgetSent, rememberSent, sentAttached } from "./chat/Attached";
import { forgetComposers } from "./chat/Composer";
import { SentRow } from "./chat/LiveRows";
import { CHANGED_SINCE, ClaudeMdPane } from "./chrome/ClaudeMd";
import { SettingsPage } from "./chrome/Settings";
import { overLimits, periodStarts, SPEND_COUNTS, spent } from "./chrome/spendLimits";
import { FilePane, SourceFile } from "./chat/FilePane";
import { ToolRow } from "./chat/ToolRow";
import type { Finding, LiveState, SentPrompt, TextDelta, ToolCall } from "./generated/core";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const CRLF = "\r\n";
const LF = "\n";
const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 228: a finding's file link opens at its line", () => {
  const ROOT = "E:/dev/atlas";
  function findings(line: number | null): ToolCall {
    const found: Finding = {
      file: "crates/a.rs",
      line,
      shortSummary: "The guard is bypassed",
      summary: null,
      failureScenario: null,
      category: null,
      verdict: null,
      outcome: null,
    };
    return {
      id: "t",
      name: "ReportFindings",
      subject: null,
      agent: null,
      background: false,
      job: null,
      jobState: null,
      time: null,
      input: { text: "{}", fullLen: 2, source: { offset: 0, len: 2, block: 0 } },
      reports: [],
      result: {
        text: { text: "1 finding reported.", fullLen: 19, source: { offset: 3, len: 19, block: 0 } },
        isError: false,
        images: [],
        time: null,
        detail: { kind: "findings", level: "high", findings: [found], leftOut: 0 },
        launched: false,
        task: null,
      },
    };
  }

  test("the link takes its line to the source sheet", () => {
    render(<ToolRow session="s" call={findings(56)} root={ROOT} />);
    fireEvent.click(screen.getByRole("button", { name: "crates/a.rs:56" }));
    expect(useHive.getState().sheet).toEqual({ session: "s", kind: "source", root: ROOT, path: "crates/a.rs", line: 56 });
  });

  test("a finding with no line opens at the top, as before", () => {
    render(<ToolRow session="s" call={findings(null)} root={ROOT} />);
    fireEvent.click(screen.getByRole("button", { name: "crates/a.rs" }));
    expect(useHive.getState().sheet).toEqual({ session: "s", kind: "source", root: ROOT, path: "crates/a.rs" });
  });

  test("the sheet marks the line and scrolls it into view, a Markdown file as text", async () => {
    fake.readFile = async () => ({ text: "# One\n\ntwo\nthree\n", fullLen: 17, binary: false, version: null });
    const scrolled = vi.fn();
    const before = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrolled;
    try {
      render(<SourceFile root={ROOT} path="notes/a.md" line={3} />);
      const mark = await screen.findByLabelText("Line 3");
      expect(mark.style.getPropertyValue("--mark-line")).toBe("2");
      // The scroll runs in an effect after the mark is drawn: waited for, not read at once.
      await waitFor(() => expect(scrolled).toHaveBeenCalled());
      expect(screen.getByRole("button", { name: "Text" }).getAttribute("aria-pressed")).toBe("true");
    } finally {
      Element.prototype.scrollIntoView = before;
    }
  });

  test("with no line, nothing is marked and a Markdown file opens formatted", async () => {
    fake.readFile = async () => ({ text: "# One\n", fullLen: 6, binary: false, version: null });
    render(<SourceFile root={ROOT} path="notes/a.md" />);
    await screen.findByRole("button", { name: "Formatted" });
    expect(screen.getByRole("button", { name: "Formatted" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.queryByLabelText(/^Line /)).toBeNull();
  });
});

describe("item 211: spend limits for a login with no plan bars", () => {
  const live = (session: string, spendUsd: number) => ({ [session]: { session, spendUsd } }) as never;

  test("the periods start at local midnight, on Monday and on the 1st", () => {
    // Wednesday 2026-11-04, 15:30 local.
    const now = new Date(2026, 10, 4, 15, 30).getTime();
    const starts = periodStarts(now);
    expect(new Date(starts.day)).toEqual(new Date(2026, 10, 4));
    expect(new Date(starts.week)).toEqual(new Date(2026, 10, 2));
    expect(new Date(starts.month)).toEqual(new Date(2026, 10, 1));
    expect(starts.since).toBe(starts.month);
    // A week that began last month reads from its Monday.
    expect(periodStarts(new Date(2026, 11, 2, 9).getTime()).since).toBe(new Date(2026, 10, 30).getTime());
  });

  test("spend adds core's points by period and what a live session reported since its last cost line", () => {
    const now = new Date(2026, 10, 4, 15, 30).getTime();
    const period = {
      points: [
        { atMs: new Date(2026, 10, 1, 10).getTime(), micros: 1_000_000 },
        { atMs: new Date(2026, 10, 3, 10).getTime(), micros: 2_000_000 },
        { atMs: new Date(2026, 10, 4, 9).getTime(), micros: 4_000_000 },
      ],
      lastTotals: { s: 10_000_000 },
    };
    const used = spent(period, live("s", 10.5), now);
    expect(used).toEqual({ day: 4_500_000, week: 6_500_000, month: 7_500_000 });
    expect(overLimits(used, { day: 4_500_000, week: null, month: 8_000_000 })).toEqual(["day"]);
    expect(overLimits(used, { day: null, week: null, month: null })).toEqual([]);
  });

  async function chat(limits: { day: number | null; week: number | null; month: number | null }, micros: number) {
    fake.settingsState = { ...fake.settingsState, planUsage: null, spendLimits: limits };
    fake.periodSpend = { points: [{ atMs: Date.now(), micros }], lastTotals: {} };
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await waitFor(() => expect(useHive.getState().periodSpend).not.toBeNull());
  }

  test("the bars show where the plan's would, one for each limit set", async () => {
    await chat({ day: 10_000_000, week: null, month: 100_000_000 }, 5_000_000);
    const today = await screen.findByRole("meter", { name: "Today spend limit" });
    expect(today.getAttribute("aria-valuenow")).toBe("50");
    expect(screen.getByRole("meter", { name: "Month spend limit" }).getAttribute("aria-valuenow")).toBe("5");
    expect(screen.queryByRole("meter", { name: "Week spend limit" })).toBeNull();
  });

  // Item 252 (7b.25, decided 2026-11-10): the bars say what they count, since an enterprise
  // account's own figure (/cost) also counts use outside this machine's sessions.
  test("a bar's tip says what the bars count", async () => {
    await chat({ day: 10_000_000, week: null, month: null }, 5_000_000);
    const today = await screen.findByRole("meter", { name: "Today spend limit" });
    expect(today.parentElement!.getAttribute("title")).toContain(SPEND_COUNTS);
    expect(SPEND_COUNTS).toContain("this machine's Claude Code sessions");
  });

  test("past a limit, a send asks first; Send anyway sends, Not now does not", async () => {
    await chat({ day: 1_000_000, week: null, month: null }, 2_000_000);
    const box = screen.getByRole("textbox", { name: "Message" });
    fireEvent.change(box, { target: { value: "go on" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Past today's spend limit. Send anyway?")).toBeTruthy();
    expect(fake.calls.some((c) => c.startsWith("send"))).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Not now" }));
    expect(screen.queryByText(/spend limit. Send anyway/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send anyway" }));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("send"))).toBe(true));
  });

  test("review 1: Send anyway after Resume anyway keeps resuming anyway", async () => {
    await chat({ day: 1_000_000, week: null, month: null }, 2_000_000);
    const targets: { resumeUnknown: boolean }[] = [];
    const send = fake.send.bind(fake);
    fake.send = async (target, message) => {
      targets.push(target as never);
      return send(target, message);
    };
    const refused: LiveState = {
      session: "cinder-s0",
      revision: 999,
      textSeq: 0,
      process: { kind: "asleep" },
      turn: { kind: "idle" },
      model: null,
      typedModel: null,
      mode: null,
      effort: null,
      cards: [],
      decisions: [],
      sent: [],
      spendUsd: 0,
      local: null,
      agentCards: [],
      agents: [],
      agentOf: null,
      turns: 0,
      jobs: [],
      foreground: [],
      overlay: null,
      notice: "Live status is unknown.",
      refused: { kind: "unknown" } as never,
      info: null,
      sites: [],
      proposals: [], elicitations: [],
    };
    act(() => fake.live.emitState(refused));
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "go on" } });
    fireEvent.click(await screen.findByRole("button", { name: "Resume anyway" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send anyway" }));
    await waitFor(() => expect(targets.length).toBe(1));
    expect(targets[0]!.resumeUnknown).toBe(true);
  });

  test("review 10: a limit is saved as typed in whole, not at each key", async () => {
    fake.settingsState = { ...fake.settingsState, spendLimits: { day: null, week: null, month: null } };
    act(() => useHive.setState({ settings: structuredClone(fake.settingsState) }));
    useHive.setState({ settingsSection: "usage" });
    render(<SettingsPage />);
    const box = (await screen.findByRole("spinbutton", { name: /Spend limit for a day/ })) as HTMLInputElement;
    fireEvent.change(box, { target: { value: "0" } });
    expect(box.value).toBe("0");
    fireEvent.change(box, { target: { value: "0.5" } });
    expect(fake.calls.some((c) => c.startsWith("setSpendLimits"))).toBe(false);
    fireEvent.blur(box);
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("setSpendLimits"))).toEqual(['setSpendLimits {"day":500000,"week":null,"month":null}']));
  });

  test("re-review 1: a limit typed and left by closing the page is kept", async () => {
    fake.settingsState = { ...fake.settingsState, spendLimits: { day: null, week: null, month: null } };
    act(() => useHive.setState({ settings: structuredClone(fake.settingsState) }));
    useHive.setState({ settingsSection: "usage" });
    const page = render(<SettingsPage />);
    fireEvent.change(await screen.findByRole("spinbutton", { name: /Spend limit for a day/ }), { target: { value: "5" } });
    page.unmount();
    await waitFor(() => expect(fake.calls).toContain('setSpendLimits {"day":5000000,"week":null,"month":null}'));
  });

  test("re-review 2: a limit read after the page opened shows, and a blur does not wipe it", async () => {
    act(() => useHive.setState({ settings: { ...structuredClone(fake.settingsState), spendLimits: { day: null, week: null, month: null } } }));
    useHive.setState({ settingsSection: "usage" });
    render(<SettingsPage />);
    const box = (await screen.findByRole("spinbutton", { name: /Spend limit for a day/ })) as HTMLInputElement;
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, spendLimits: { day: 7_000_000, week: null, month: null } } }));
    expect(box.value).toBe("7");
    fireEvent.blur(box);
    expect(fake.calls.some((c) => c.startsWith("setSpendLimits"))).toBe(false);
  });

  test("under every limit, a send goes as before", async () => {
    await chat({ day: 10_000_000, week: null, month: null }, 2_000_000);
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "go on" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("send"))).toBe(true));
    expect(screen.queryByText(/spend limit. Send anyway/)).toBeNull();
  });
});

describe("item 220: the file pane writes, on the user's own act", () => {
  const ROOT = "E:\\Dev\\p";
  async function pane() {
    setIpc({
      ...fake,
      listFolder: async (_root: string, folder: string) =>
        folder === ""
          ? { entries: [{ name: "src", kind: "folder" }, { name: "README.md", kind: "file" }], cut: false }
          : { entries: [{ name: "main.rs", kind: "file" }], cut: false },
    } as never);
    act(() => useHive.setState({ filesOpen: { "E:/p": ["src"] } }));
    render(<FilePane session="s" project="E:/p" root={ROOT} open />);
    return screen.findByRole("button", { name: "main.rs" });
  }
  const menu = () => screen.getByRole("menu");

  test("a file renames, asked first, and its open sheet follows it", async () => {
    act(() => useHive.setState({ sheet: { session: "s", kind: "source", root: ROOT, path: "src/main.rs" } }));
    fireEvent.contextMenu(await pane());
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Rename…" }));
    const name = within(menu()).getByRole("textbox", { name: "New name" }) as HTMLInputElement;
    expect(name.value).toBe("main.rs");
    fireEvent.change(name, { target: { value: "lib.rs" } });
    fireEvent.click(within(menu()).getByRole("button", { name: "Rename" }));
    await waitFor(() => expect(fake.calls).toContain(`renameEntry ${ROOT} src/main.rs lib.rs`));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(useHive.getState().sheet).toMatchObject({ kind: "source", path: "src/lib.rs" });
  });

  test("a new folder in a folder, a move, and a delete to the Recycle Bin", async () => {
    await pane();
    fireEvent.contextMenu(screen.getByRole("button", { name: "src" }));
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "New folder…" }));
    fireEvent.change(within(menu()).getByRole("textbox"), { target: { value: "deep" } });
    fireEvent.click(within(menu()).getByRole("button", { name: "Make" }));
    await waitFor(() => expect(fake.calls).toContain(`makeFolder ${ROOT} src deep`));

    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    fireEvent.contextMenu(screen.getByRole("button", { name: "README.md" }));
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Move to…" }));
    fireEvent.change(within(menu()).getByRole("textbox"), { target: { value: "src/" } });
    fireEvent.click(within(menu()).getByRole("button", { name: "Move" }));
    await waitFor(() => expect(fake.calls).toContain(`moveEntry ${ROOT} README.md src`));

    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    fireEvent.contextMenu(screen.getByRole("button", { name: "README.md" }));
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Delete…" }));
    expect(within(menu()).getByText("Move README.md to the Recycle Bin?")).toBeTruthy();
    expect(fake.calls.some((c) => c.startsWith("deleteEntries"))).toBe(false);
    fireEvent.click(within(menu()).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(fake.calls).toContain(`deleteEntries ${ROOT} README.md`));
  });

  test("the header's New folder asks for the name at once, with nothing else in the way (the user's check)", async () => {
    await pane();
    fireEvent.click(screen.getByRole("button", { name: "New folder" }));
    const name = within(menu()).getByRole("textbox", { name: "New folder's name" });
    expect(within(menu()).queryAllByRole("menuitem")).toEqual([]);
    fireEvent.change(name, { target: { value: "made" } });
    fireEvent.click(within(menu()).getByRole("button", { name: "Make" }));
    await waitFor(() => expect(fake.calls).toContain(`makeFolder ${ROOT}  made`));
  });

  test("Cancel closes the menu, not back to its other items (the user's check)", async () => {
    await pane();
    fireEvent.click(screen.getByRole("button", { name: "New folder" }));
    fireEvent.click(within(menu()).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.contextMenu(screen.getByRole("button", { name: "README.md" }));
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Rename…" }));
    fireEvent.click(within(menu()).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(fake.calls.some((c) => c.startsWith("makeFolder") || c.startsWith("renameEntry"))).toBe(false);
  });

  test("review 2: a new folder in a folder leaves an open sheet where it is", async () => {
    act(() => useHive.setState({ sheet: { session: "s", kind: "source", root: ROOT, path: "src/main.rs" } }));
    await pane();
    fireEvent.contextMenu(screen.getByRole("button", { name: "src" }));
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "New folder…" }));
    fireEvent.change(within(menu()).getByRole("textbox"), { target: { value: "deep" } });
    fireEvent.click(within(menu()).getByRole("button", { name: "Make" }));
    await waitFor(() => expect(fake.calls).toContain(`makeFolder ${ROOT} src deep`));
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(useHive.getState().sheet).toMatchObject({ kind: "source", path: "src/main.rs" });
  });

  test("review 5: the header's New folder puts the cursor in the name box", async () => {
    await pane();
    fireEvent.click(screen.getByRole("button", { name: "New folder" }));
    await act(async () => {});
    expect(document.activeElement).toBe(within(menu()).getByRole("textbox", { name: "New folder's name" }));
  });

  test("review 3: a file with Windows line ends keeps them when saved", async () => {
    fake.readFile = async () => ({ text: "a\r\nb\r\n", fullLen: 6, binary: false, version: "v-crlf" });
    let saved = "";
    fake.saveFile = async (_root, _path, text) => {
      saved = text;
      return { text, fullLen: text.length, binary: false, version: "v2" };
    };
    render(<SourceFile root={ROOT} path="run.ps1" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    // As the box gives it back: its value has \n alone.
    fireEvent.change(screen.getByRole("textbox", { name: "Edit run.ps1" }), { target: { value: "a\nb\nc\n" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(saved).toBe("a\r\nb\r\nc\r\n"));
  });

  test("re-review 4: a text file not UTF-8 says why it is not edited", async () => {
    fake.readFile = async () => ({ text: "caf\ufffd", fullLen: 4, binary: false, version: null });
    render(<SourceFile root={ROOT} path="latin1.txt" />);
    expect(await screen.findByText(/not UTF-8 text, so it is not edited here/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
  });

  test("re-review 5: a file of mixed line ends keeps the box's", async () => {
    fake.readFile = async () => ({ text: "a" + CRLF + "b" + LF, fullLen: 5, binary: false, version: "v-mixed" });
    let saved = "";
    fake.saveFile = async (_root, _path, text) => {
      saved = text;
      return { text, fullLen: text.length, binary: false, version: "v2" };
    };
    render(<SourceFile root={ROOT} path="mixed.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit mixed.txt" }), { target: { value: "a" + LF + "b" + LF + "c" + LF } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(saved).toBe("a" + LF + "b" + LF + "c" + LF));
  });

  test("an edit is kept when the sheet closes, and comes back unsaved on its version (the user's decision)", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v-kept" });
    const sheet = render(<SourceFile root={ROOT} path="kept.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit kept.txt" }), { target: { value: "typed" } });
    sheet.unmount();
    // The file changed on disk meanwhile; the draft still says what it was made on.
    fake.readFile = async () => ({ text: "changed", fullLen: 7, binary: false, version: "v-new" });
    let version = "";
    fake.saveFile = async (_root, _path, text, v) => {
      version = v;
      return { text, fullLen: text.length, binary: false, version: "v3" };
    };
    render(<SourceFile root={ROOT} path="kept.txt" />);
    const box = (await screen.findByRole("textbox", { name: "Edit kept.txt" })) as HTMLTextAreaElement;
    expect(box.value).toBe("typed");
    expect(screen.getByText(/Not saved:/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(version).toBe("v-kept"));
  });

  test("a saved or cancelled edit is not kept", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v-gone" });
    const sheet = render(<SourceFile root={ROOT} path="gone.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit gone.txt" }), { target: { value: "typed" } });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    sheet.unmount();
    render(<SourceFile root={ROOT} path="gone.txt" />);
    await screen.findByRole("button", { name: "Edit" });
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  test("a refusal is said in the menu, which stays", async () => {
    fake.renameEntry = async () => Promise.reject("something of that name is there already");
    fireEvent.contextMenu(await pane());
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "Rename…" }));
    fireEvent.click(within(menu()).getByRole("button", { name: "Rename" }));
    expect(await within(menu()).findByText("something of that name is there already")).toBeTruthy();
  });

  test("a text file read whole is edited and saved at the version read; a file changed since is refused", async () => {
    render(<SourceFile root={ROOT} path="src/main.rs" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    const box = screen.getByRole("textbox", { name: "Edit src/main.rs" }) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "fn main() {}" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain(`saveFile ${ROOT} src/main.rs v-src/main.rs`));
    await waitFor(() => expect(screen.queryByRole("textbox")).toBeNull());
    // Saved, its version moved on; the fake refuses the old one.
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fake.saveFile = async () => Promise.reject("this file changed on disk since Hive read it, so nothing was saved");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "again" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("this file changed on disk since Hive read it, so nothing was saved")).toBeTruthy();
    expect(screen.getByRole("textbox")).toBeTruthy();
  });

  test("a file with no version (not text, or too large) offers no Edit", async () => {
    fake.readFile = async () => ({ text: "x".repeat(10), fullLen: 99_999_999, binary: false, version: null });
    render(<SourceFile root={ROOT} path="big.log" />);
    await screen.findByText(/Only the start of this file is shown/);
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
  });
});

describe("items 215 to 217: changes accepted while their editor is not open", () => {
  const P = "E:\\p";
  async function listening() {
    act(() => useHive.setState({ view: { kind: "hive" }, claudeMdHeld: {}, claudeMdEdits: [], overview: { chat: { folder: "", folders: [] }, tiles: [{ key: P, name: "p", path: P }] } as never }));
    let stop = () => undefined as void;
    await act(async () => {
      stop = useHive.getState().start();
      await Promise.resolve();
    });
    return stop;
  }
  const versioned = () => waitFor(() => expect(useHive.getState().claudeMdEdits.every((e) => e.version !== undefined)).toBe(true));

  test("215: a second, for another project or file, waits beside the first", async () => {
    const stop = await listening();
    act(() => fake.emitClaudeMdEdit({ project: P, file: "global", text: "# One" }));
    act(() => fake.emitClaudeMdEdit({ project: "E:\\q", file: "project", text: "# Two" }));
    expect(useHive.getState().claudeMdEdits.map((e) => e.text)).toEqual(["# One", "# Two"]);
    await versioned();
    stop();
  });

  test("215, in the twins: a skill's and an agent's changes each wait beside the first too", async () => {
    const stop = await listening();
    act(() => useHive.setState({ skillEdits: [], agentEdits: [] }));
    act(() => {
      fake.emitSkillEdit({ project: P, file: { scope: "global", skill: "a", path: "SKILL.md" }, text: "one" });
      fake.emitSkillEdit({ project: "E:\\q", file: { scope: "global", skill: "b", path: "SKILL.md" }, text: "two" });
      fake.emitAgentEdit({ project: P, file: { scope: "global", name: "x" }, text: "one" });
      fake.emitAgentEdit({ project: "E:\\q", file: { scope: "global", name: "y" }, text: "two" });
    });
    expect(useHive.getState().skillEdits.map((e) => e.text)).toEqual(["one", "two"]);
    expect(useHive.getState().agentEdits.map((e) => e.text)).toEqual(["one", "two"]);
    await waitFor(() => expect(useHive.getState().skillEdits.every((e) => e.version !== undefined)).toBe(true));
    stop();
  });

  test("216: the file changed before the editor opens: the change opens unsaved and Save is refused", async () => {
    fake.claudeMd.global = { text: "before", path: "CLAUDE.md", version: "1" };
    const stop = await listening();
    act(() => fake.emitClaudeMdEdit({ project: P, file: "global", text: "# New" }));
    await versioned();
    expect(useHive.getState().claudeMdEdits[0]!.version).toBe("1");
    fake.claudeMd.global = { text: "changed on disk", path: "CLAUDE.md", version: "2" };
    act(() => useHive.setState({ claudeMdOpen: P, claudeMdDirty: false, claudeMdLeaving: false }));
    render(<ClaudeMdPane project={P} name="p" />);
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    await waitFor(() => expect(box.value).toBe("# New"));
    expect(screen.getByText(CHANGED_SINCE)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("claudeMdSave global"))).toBe(true));
    expect(fake.calls.find((c) => c.startsWith("claudeMdSave global"))!.endsWith(" 1")).toBe(true);
    expect(fake.claudeMd.global.text).toBe("changed on disk");
    stop();
  });

  test("216: with the file as it was, the change saves as before", async () => {
    fake.claudeMd.global = { text: "before", path: "CLAUDE.md", version: "1" };
    const stop = await listening();
    act(() => fake.emitClaudeMdEdit({ project: P, file: "global", text: "# New" }));
    await versioned();
    act(() => useHive.setState({ claudeMdOpen: P, claudeMdDirty: false, claudeMdLeaving: false }));
    render(<ClaudeMdPane project={P} name="p" />);
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    await waitFor(() => expect(box.value).toBe("# New"));
    expect(screen.queryByText(CHANGED_SINCE)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.claudeMd.global.text).toBe("# New"));
    stop();
  });

  test("217: the star stays, and core is told nothing, while a change waits on a file that will not read", async () => {
    const stop = await listening();
    fake.claudeMdRead = async () => {
      throw "the file could not be read";
    };
    act(() => fake.emitClaudeMdEdit({ project: P, file: "global", text: "# New" }));
    await versioned();
    expect(useHive.getState().claudeMdHeld[P]).toBe(true);
    act(() => useHive.setState({ claudeMdOpen: P, claudeMdDirty: false, claudeMdLeaving: false }));
    render(<ClaudeMdPane project={P} name="p" />);
    await act(async () => new Promise((r) => setTimeout(r, 1500)));
    expect(useHive.getState().claudeMdHeld[P]).toBe(true);
    expect(fake.calls.filter((c) => c.startsWith(`claudeMdEditor ${P}`))).toEqual([]);
    stop();
  });
});

describe("item 214: a match past a command output's cut", () => {
  async function opened() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().sessions["cinder-s0"]?.items.length).toBeGreaterThan(0));
    return useHive.getState().sessions["cinder-s0"]!.items[0]!;
  }
  function searchWith(item: { id: string; pos: number }, whole: { offset: number; len: number; block: number } | null) {
    act(() =>
      useHive.setState({
        search: {
          session: "cinder-s0",
          query: "zephyrine",
          hits: [{ item: item.id, pos: item.pos, before: "", found: "zephyrine", after: "", whole }],
          total: 1,
          complete: true,
          current: 0,
          asked: 1,
        },
      }),
    );
  }

  test("opens that output whole, as its Show all does", async () => {
    const item = await opened();
    searchWith(item, { offset: 4242, len: 10, block: 0 });
    await waitFor(() => expect(fake.calls).toContain("payload cinder-s0 4242"));
  });

  test("a match the row shows opens nothing", async () => {
    const item = await opened();
    const payloads = () => fake.calls.filter((c) => c.startsWith("payload cinder-s0")).length;
    await act(async () => new Promise((r) => setTimeout(r, 50)));
    const before = payloads();
    searchWith(item, null);
    await act(async () => new Promise((r) => setTimeout(r, 50)));
    expect(payloads()).toBe(before);
  });
});

describe("item 222: a delta shows once, whichever comes first, it or the state", () => {
  const SESSION = "cinder-s0";
  async function open() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: SESSION }));
  }
  const delta = (seq: number, text: string): TextDelta => ({ session: SESSION, messageId: "m", index: 0, kind: "text", tool: null, text, seq });
  function stateWith(text: string, textSeq: number): LiveState {
    return {
      session: SESSION,
      revision: 500,
      textSeq,
      process: { kind: "live", pid: 1, sinceMs: 0 },
      turn: { kind: "working", sinceMs: Date.now() },
      model: null,
      typedModel: null,
      mode: null,
      effort: null,
      cards: [],
      decisions: [],
      sent: [],
      spendUsd: 0,
      local: null,
      agentCards: [],
      agents: [],
      agentOf: null,
      turns: 0,
      jobs: [],
      foreground: [],
      overlay: { messageId: "m", blocks: [{ index: 0, kind: "text", text, tool: null }] },
      notice: null,
      refused: null,
      info: null,
      sites: [],
      proposals: [], elicitations: [],
    };
  }
  const shown = () => useHive.getState().overlays[SESSION]?.blocks[0]?.text;
  const frame = () => act(async () => new Promise((r) => setTimeout(r, 40)));

  test("one the state already holds is not added again (a UI reloading mid-stream)", async () => {
    await open();
    act(() => fake.live.emitState(stateWith("Hello", 2)));
    act(() => {
      fake.live.emitText(delta(2, "lo"));
      fake.live.emitText(delta(3, " world"));
    });
    await frame();
    expect(shown()).toBe("Hello world");
  });

  test("one that arrived before a state that does not hold it is kept", async () => {
    await open();
    act(() => {
      fake.live.emitText(delta(3, " world"));
      fake.live.emitState(stateWith("Hello", 2));
    });
    await frame();
    expect(shown()).toBe("Hello world");
  });
});

describe("item 225: attachment-only messages each keep their own preview", () => {
  const file = (name: string): Attached => ({ name, attachment: { kind: "text", title: name, text: `the text of ${name}` } });
  const prompt = (uuid: string): SentPrompt => ({ uuid, text: "", attachments: 1, sentMs: Date.now(), joinedTurn: false });

  test("two sent with no text show each its own file", () => {
    forgetSent();
    rememberSent("s", "u1", [file("first.txt")]);
    rememberSent("s", "u2", [file("second.txt")]);
    render(
      <>
        <SentRow session="s" prompt={prompt("u1")} />
        <SentRow session="s" prompt={prompt("u2")} />
      </>,
    );
    const rows = document.querySelectorAll(".prompt.sent");
    expect(rows[0]!.textContent).toContain("first.txt");
    expect(rows[0]!.textContent).not.toContain("second.txt");
    expect(rows[1]!.textContent).toContain("second.txt");
  });

  test("the composer keeps a message's files under the uuid it sends", async () => {
    let sentUuid = "";
    const send = fake.send.bind(fake);
    fake.send = async (target, message) => {
      sentUuid = message.uuid;
      return send(target, message);
    };
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    fireEvent.change(screen.getByLabelText("Attach files"), { target: { files: [new File(["x"], "only.txt", { type: "text/plain" })] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(sentUuid).not.toBe(""));
    expect(sentAttached("cinder-s0", sentUuid)?.map((a) => a.name)).toEqual(["only.txt"]);
  });
});

describe("item 226: an undo leaves no text selected", () => {
  async function box() {
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    return screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  }

  test("text an undo brings back is not left selected, so typing does not replace it", async () => {
    const message = await box();
    fireEvent.change(message, { target: { value: "1. a\n2. b\n3. c" } });
    // As Chromium leaves it after undoing a renumbering: the restored text selected.
    message.setSelectionRange(5, 14);
    fireEvent.input(message, { target: { value: "1. a\n2. b\n3. c" }, inputType: "historyUndo" });
    expect([message.selectionStart, message.selectionEnd]).toEqual([14, 14]);
  });

  test("a selection made by typing or by hand stays", async () => {
    const message = await box();
    fireEvent.change(message, { target: { value: "hello there" } });
    message.setSelectionRange(0, 5);
    fireEvent.input(message, { target: { value: "hello there" }, inputType: "insertText" });
    expect([message.selectionStart, message.selectionEnd]).toEqual([0, 5]);
  });
});

describe("item 229: a card answered on another device", () => {
  function bash(): ToolCall {
    return {
      id: "t",
      name: "Bash",
      subject: "ls",
      agent: null,
      background: false,
      job: null,
      jobState: null,
      time: null,
      input: { text: '{"command":"ls"}', fullLen: 16, source: { offset: 0, len: 16, block: 0 } },
      reports: [],
      result: null,
    };
  }

  test("the row says where it was answered, not that the user denied it", () => {
    useHive.setState({
      live: { s: { decisions: [{ toolUseId: "t", tool: "Bash", choice: "elsewhere", rule: null, waitedMs: 4000 }] } } as never,
    });
    render(<ToolRow session="s" call={bash()} root={null} />);
    expect(screen.getByText("Answered on another device")).toBeTruthy();
    expect(screen.queryByText(/denied/i)).toBeNull();
  });
});

describe("item 219: a tile kept with no sessions", () => {
  test("opening it shows its Focus view, where New session is", async () => {
    render(<App />);
    await findTile("cinder");
    const overview = useHive.getState().overview!;
    act(() =>
      useHive.setState({
        overview: { ...overview, tiles: overview.tiles.map((t) => (t.name === "cinder" ? { ...t, sessions: [] } : t)) },
      }),
    );
    const key = overview.tiles.find((t) => t.name === "cinder")!.key;
    act(() => useHive.getState().openProject(key));
    expect(useHive.getState().view).toMatchObject({ kind: "focus" });
    expect(await screen.findByRole("button", { name: "New session" })).toBeTruthy();
  });
});

describe("item 218: what is typed during a send's wait stays when it lands", () => {
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const attachments = () => screen.queryByRole("list", { name: "Attachments" });

  /** A composer on cinder holding "first" and shot.txt, its sends held until `land()`. */
  async function held() {
    let land = () => {};
    const send = fake.send.bind(fake);
    fake.send = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return send(...args);
    };
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    fireEvent.change(screen.getByLabelText("Attach files"), { target: { files: [new File(["hello"], "shot.txt", { type: "text/plain" })] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.change(box(), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    return () => act(async () => land());
  }

  test("a box left alone is cleared, as before", async () => {
    const land = await held();
    await land();
    await waitFor(() => expect(box().value).toBe(""));
    expect(attachments()).toBeNull();
  });

  test("text typed after the message keeps what was typed, less the message sent", async () => {
    const land = await held();
    fireEvent.change(box(), { target: { value: "first and more" } });
    await land();
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("send"))).toBe(true));
    await act(async () => {});
    expect(box().value).toBe("and more");
  });

  test("a box rewritten during the wait keeps all of it", async () => {
    const land = await held();
    fireEvent.change(box(), { target: { value: "something else" } });
    await land();
    await act(async () => {});
    expect(box().value).toBe("something else");
  });

  test("a file added during the wait stays; the one sent goes", async () => {
    const land = await held();
    fireEvent.change(screen.getByLabelText("Attach files"), { target: { files: [new File(["more"], "late.txt", { type: "text/plain" })] } });
    await within(attachments()!).findByText(/late\.txt/);
    await land();
    await act(async () => {});
    const list = attachments()?.textContent ?? "";
    expect(list).toContain("late.txt");
    expect(list).not.toContain("shot.txt");
  });
});
