// Phase 7b.18: the eighteenth dogfooding batch.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import { App } from "./App";
import { type Attached, rememberSent } from "./chat/Attached";
import { HIGHLIGHT_MAX, languageOfFile } from "./chat/code";
import chatCss from "./chat/chat.css?raw";
import { forgetComposers, PASTE_ATTACH_MIN } from "./chat/Composer";
import { ItemRow } from "./chat/ItemRow";
import { clockTime } from "./chat/format";
import { ProposalRow, SentRow } from "./chat/LiveRows";
import { RowTime } from "./chat/RowTime";
import { CleanupDialog, olderThan } from "./chrome/Cleanup";
import { forgetSkillsAway, SkillsPane } from "./chrome/Skills";
import { InstructionsButton } from "./chrome/Instructions";
import { ClaudeMdPane, forgetAway } from "./chrome/ClaudeMd";
import notesCss from "./chrome/notes.css?raw";
import { createFake, type Fake } from "./fake";
import { PREVIEW_WIDTH_DEFAULT, type ProposalCard, type SentPrompt, type SessionSummary, TEXT_MAX_BYTES } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
import { findTile } from "./testTiles";
import { unsavedWords } from "./hive/fade";

const initial = useHive.getState();
const PROJECT = "E:/p";

let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  forgetAway();
  forgetComposers();
  forgetSkillsAway();
  fake = createFake();
  setIpc(fake);
  await act(async () => {
    useHive.setState({ settings: fake.settingsState });
    await Promise.resolve();
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** The block of one selector in a stylesheet. */
function rule(css: string, selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf("}", at));
}

describe("item 173: the right panel's side jobs", () => {
  test("list a skill and a subagent and no background shell, whose row in the conversation has it", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    expect(await within(panel).findByRole("button", { name: /^Explore: see what it is doing$/ })).toBeDefined();
    expect(within(panel).getByRole("button", { name: /^doc-reconcile: see what it is doing$/ })).toBeDefined();
    expect(within(panel).queryByRole("button", { name: /^cargo test --watch: / })).toBeNull();
    expect(useHive.getState().facts["cinder-s0"]?.jobs.some((j) => j.kind === "shell")).toBe(true);
  });
});

describe("items 171 and 172: what is attached shows as itself", () => {
  const image: Attached = { name: "image.png", attachment: { kind: "image", mediaType: "image/png", data: "AAAA" } };
  const LONG = Array.from({ length: 200 }, (_, i) => `line ${i} of the paste`).join("\n");

  async function box() {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    return (await screen.findByRole("textbox", { name: "Message" })) as HTMLTextAreaElement;
  }
  const paste = (el: HTMLElement, text: string, files: File[] = []) =>
    fireEvent.paste(el, { clipboardData: { files, getData: () => text } });

  test("a pasted image shows as its picture, with no 'image.png' in the words", async () => {
    const message = await box();
    paste(message, "", [new File([new Uint8Array([1, 2, 3])], "image.png", { type: "image/png" })]);
    const list = await screen.findByRole("list", { name: "Attachments" });
    const img = await within(list).findByRole("img", { name: "image.png" });
    expect(img.getAttribute("src")).toMatch(/^data:image\/png;base64,/);
    expect(within(list).queryByText("image.png")).toBeNull();
    expect(within(list).getByRole("button", { name: "Remove image.png" })).toBeDefined();
  });

  test("a sent row shows the picture the composer kept, and says how many when it kept none", () => {
    const prompt = { uuid: "u", text: "see this", attachments: 1, sentMs: 0, joinedTurn: false } as SentPrompt;
    // Kept by the message's uuid since 7b.22's item 225 (by its text before).
    rememberSent("s", "u", [image]);
    const shown = render(<SentRow session="s" prompt={prompt} />);
    expect(screen.getByRole("img", { name: "image.png" })).toBeDefined();
    expect(screen.queryByText("1 attachment")).toBeNull();
    shown.unmount();
    render(<SentRow session="another" prompt={prompt} />);
    expect(screen.getByText("1 attachment")).toBeDefined();
  });

  test("a long paste becomes a card of its first lines, and goes as a text attachment", async () => {
    const message = await box();
    paste(message, LONG.replace(/\n/g, "\r\n"));
    expect(message.value).toBe("");
    const list = await screen.findByRole("list", { name: "Attachments" });
    expect(within(list).getByText("Pasted text")).toBeDefined();
    expect(within(list).getByText(`${LONG.length.toLocaleString("en-US")} characters`)).toBeDefined();
    const card = list.querySelector(".attached-lines")!;
    expect(card.textContent).toContain("line 0 of the paste");
    expect(card.textContent).not.toContain("line 6 of the paste");
    paste(message, LONG);
    expect(within(list).getByRole("button", { name: "Remove Pasted text 2" })).toBeDefined();
  });

  test("a paste under the line goes in the box, and one at it does not", async () => {
    const message = await box();
    expect(paste(message, "x".repeat(PASTE_ATTACH_MIN - 1))).toBe(true);
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
    expect(paste(message, "x".repeat(PASTE_ATTACH_MIN))).toBe(false);
    expect(await screen.findByRole("list", { name: "Attachments" })).toBeDefined();
  });

  test("a text sent as an attachment can be read back from its name, and a PDF stays a name", async () => {
    const asked: unknown[] = [];
    setIpc({
      ...fake,
      payload: async (_session: string, source: unknown) => {
        asked.push(source);
        return { kind: "text", text: "the whole paste" };
      },
    } as never);
    const source = { offset: 0, len: 1, block: 1 };
    const document = (mediaType: string, title: string) => ({ kind: "document", mediaType, title, source });
    const item = {
      id: "i",
      pos: 0,
      time: null,
      body: { kind: "prompt", text: "", queued: false, attachments: [document("text/plain", "Pasted text"), document("application/pdf", "a.pdf")] },
    } as never;
    render(<ItemRow session="s" item={item} root={null} />);
    expect(screen.queryByRole("button", { name: "a.pdf" })).toBeNull();
    const name = screen.getByRole("button", { name: "Pasted text" });
    expect(asked).toEqual([]);
    fireEvent.click(name);
    expect(await screen.findByText("the whole paste")).toBeDefined();
    expect(asked).toEqual([source]);
    fireEvent.click(name);
    expect(screen.queryByText("the whole paste")).toBeNull();
    fireEvent.click(name);
    expect(screen.getByText("the whole paste")).toBeDefined();
    expect(asked).toHaveLength(1);
  });

  test("a paste over what an attachment can hold goes in the box, so nothing is lost", async () => {
    const message = await box();
    expect(paste(message, "x".repeat(TEXT_MAX_BYTES + 1))).toBe(true);
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
  });
});

describe("item 167: a time on each message and tool call", () => {
  const AT = new Date(2026, 10, 2, 14, 5);
  const time = AT.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

  test("today says the time alone, another day the date too, another year the year too", () => {
    expect(clockTime(AT.toISOString(), new Date(2026, 10, 2, 23, 59))).toBe(time);
    const yesterday = clockTime(AT.toISOString(), new Date(2026, 10, 3, 0, 1))!;
    expect(yesterday).toMatch(/Nov|11/);
    expect(yesterday.endsWith(time)).toBe(true);
    expect(yesterday).not.toContain("2026");
    expect(clockTime(AT.toISOString(), new Date(2027, 0, 1))).toContain("2026");
  });

  test("a time missing or not a time shows nothing", () => {
    expect(clockTime(null)).toBeNull();
    expect(clockTime("not a time")).toBeNull();
    const { container } = render(<RowTime time="not a time" />);
    expect(container.querySelector("time")).toBeNull();
  });

  const iso = AT.toISOString();
  const row = (body: unknown) => ({ id: "i", pos: 0, time: iso, abandoned: false, body }) as never;
  const times = (el: HTMLElement) => [...el.querySelectorAll("time.row-time")].map((t) => t.getAttribute("datetime"));

  test("a prompt shows its time", () => {
    const { container } = render(<ItemRow session="s" item={row({ kind: "prompt", text: "hi", queued: false, attachments: [] })} root={null} />);
    expect(times(container)).toEqual([iso]);
  });

  test("a reply shows its own, unless a tool call opens it and says its own", () => {
    const text = { kind: "text", text: "words" };
    const shown = render(<ItemRow session="s" item={row({ kind: "reply", model: null, apiError: null, blocks: [text] })} root={null} />);
    expect(times(shown.container)).toEqual([iso]);
    shown.unmount();
    const callAt = new Date(2026, 10, 2, 14, 6).toISOString();
    const call = { id: "c", name: "Read", subject: "a", time: callAt, job: null, jobState: null, reports: [], result: null, input: { head: "", cut: false } };
    const tool = render(<ItemRow session="s" item={row({ kind: "reply", model: null, apiError: null, blocks: [{ kind: "tool", ...call }] })} root={null} />);
    expect(times(tool.container)).toEqual([callAt]);
  });

  test("a sent message shows when it went", () => {
    const sentMs = AT.getTime();
    const { container } = render(<SentRow session="s" prompt={{ uuid: "u", text: "hi", attachments: 0, sentMs, joinedTurn: false } as SentPrompt} />);
    expect(times(container)).toEqual([iso]);
  });
});

describe("item 168: a live process with no session behind it", () => {
  test("is said in words, once, whatever the count", () => {
    expect(unsavedWords(1)).toBe("1 live with no saved session");
    expect(unsavedWords(2)).toBe("2 live with no saved session");
  });

  test("the Focus view's head says so, and its tile keeps the count with the words on hover", async () => {
    fake = createFake({ now: Date.now() });
    const overview = fake.overview.bind(fake);
    fake.overview = async () => {
      const now = await overview();
      return { ...now, tiles: now.tiles.map((tile) => (tile.name === "cinder" ? { ...tile, live: tile.live + 1, unsaved: 1 } : tile)) };
    };
    setIpc(fake);
    render(<App />);
    const tile = await findTile("cinder");
    expect(tile.querySelector(".tile-state.live")?.getAttribute("title")).toBe("1 live with no saved session");
    fireEvent.keyDown(tile, { key: "f" });
    expect(await screen.findByText(/1 live with no saved session/)).toBeDefined();
  });
});

describe("item 169: cleaning up sessions", () => {
  const DAY = 24 * 60 * 60 * 1000;
  const NOW = 1_800_000_000_000;
  const session = (id: string, days: number, live = "notLive") =>
    ({ id, title: id, lastPrompt: null, modifiedMs: NOW - days * DAY, live }) as SessionSummary;
  const SESSIONS = [session("new", 1), session("month", 40), session("year", 400), session("live-old", 400, "idle"), session("unknown-old", 400, "unknown")];

  test("older than picks by age, and never a live one or one of unknown state", () => {
    expect(olderThan(SESSIONS, 30, NOW)).toEqual(["month", "year"]);
    expect(olderThan(SESSIONS, 90, NOW)).toEqual(["year"]);
    expect(olderThan(SESSIONS, 30, NOW + 365 * DAY)).toEqual(["new", "month", "year"]);
  });

  function open(session: string | null) {
    vi.spyOn(Date, "now").mockReturnValue(NOW);
    act(() => useHive.setState({ cleanup: { project: PROJECT, session } }));
    render(<CleanupDialog project={PROJECT} sessions={SESSIONS} />);
    return screen.getByRole("dialog", { name: "Clean up sessions" });
  }

  test("opened for one session it picks that one, and sends only what is picked", async () => {
    const dialog = open("new");
    fireEvent.click(within(dialog).getByRole("button", { name: "Move 1 to the Recycle Bin" }));
    await waitFor(() => expect(fake.calls).toContain(`deleteSessions ${PROJECT} new`));
    await waitFor(() => expect(useHive.getState().cleanup).toBeNull());
  });

  test("opened for the project it picks those past 30 days; an age picks again", () => {
    const dialog = open(null);
    expect(within(dialog).getByRole("button", { name: "Move 2 to the Recycle Bin" })).toBeDefined();
    fireEvent.click(within(dialog).getByRole("button", { name: "90 days" }));
    expect(within(dialog).getByRole("button", { name: "Move 1 to the Recycle Bin" })).toBeDefined();
    fireEvent.click(within(dialog).getByRole("button", { name: "Pick none" }));
    expect((within(dialog).getByRole("button", { name: "Move 0 to the Recycle Bin" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("a live session cannot be picked, and one that goes live after being picked does not go", () => {
    const dialog = open("live-old");
    const boxes = within(dialog).getAllByRole("checkbox") as HTMLInputElement[];
    expect(boxes[3]!.disabled).toBe(true);
    expect(boxes[3]!.checked).toBe(false);
    expect(within(dialog).getByRole("button", { name: "Move 0 to the Recycle Bin" })).toBeDefined();
  });

  test("a refusal stays in the dialog and says why", async () => {
    setIpc({ ...fake, deleteSessions: async () => Promise.reject(new Error("the session is live")) } as never);
    const dialog = open("new");
    fireEvent.click(within(dialog).getByRole("button", { name: "Move 1 to the Recycle Bin" }));
    expect(await within(dialog).findByText(/the session is live/)).toBeDefined();
    expect(useHive.getState().cleanup).not.toBeNull();
  });

  test("it covers the preview page, which draws over anything Hive does", () => {
    act(() => useHive.setState({ cleanup: { project: PROJECT, session: null } }));
    expect(previewCovered(useHive.getState())).toBe(true);
  });
});

describe("item 176: the skills editor", () => {
  async function pane() {
    // The view first: a move to a place opens what that place kept (items 190, 193).
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    act(() => useHive.setState({ skillsOpen: PROJECT }));
    render(<SkillsPane project={PROJECT} name="p" />);
    return screen.findByRole("region", { name: "Skills for p" });
  }
  const openStyle = async (region: HTMLElement) => {
    fireEvent.click(await within(region).findByRole("button", { name: "style" }));
    return within(region).findByRole("heading", { name: "Style" });
  };

  test("each skill sits under where it is: this project's, global or a plugin's", async () => {
    const region = await pane();
    for (const [group, skill] of [["This project", "local"], ["Global", "style"], ["Plugin, read-only", "kit:tool"]] as const) {
      const shown = await within(region).findByRole("group", { name: group });
      expect(within(shown).getByRole("button", { name: skill })).toBeDefined();
    }
  });

  test("a skill opens at its SKILL.md and lists its files, and the file says which scope it is", async () => {
    const region = await pane();
    await openStyle(region);
    const files = within(region).getByRole("list", { name: "Files of style" });
    expect(within(files).getAllByRole("button").map((b) => b.textContent)).toEqual(["SKILL.md", "references/a.md", "run.sh"]);
    expect(region.querySelector(".skills-scope")?.textContent).toBe("Global");
  });

  test("Save writes the file, only on the user's click, with the version it read", async () => {
    const region = await pane();
    await openStyle(region);
    fireEvent.click(within(region).getByRole("button", { name: "run.sh" }));
    const box = (await within(region).findByRole("textbox", { name: "run.sh of style" })) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "echo bye" } });
    const saves = () => fake.calls.filter((c) => c.startsWith("skillSave"));
    expect(saves()).toEqual([]);
    fireEvent.click(within(region).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.skillFiles["global/style/run.sh"]!.text).toBe("echo bye"));
    expect(saves()).toHaveLength(1);
    expect(saves()[0]).toContain(" 1");
    expect(await within(region).findByText("Saved")).toBeDefined();
  });

  test("a refused Save says why and keeps what was typed", async () => {
    const region = await pane();
    await openStyle(region);
    fireEvent.click(within(region).getByRole("button", { name: "run.sh" }));
    const box = (await within(region).findByRole("textbox", { name: "run.sh of style" })) as HTMLTextAreaElement;
    fake.skillFiles["global/style/run.sh"] = { ...fake.skillFiles["global/style/run.sh"]!, version: "9" };
    fireEvent.change(box, { target: { value: "mine" } });
    fireEvent.click(within(region).getByRole("button", { name: "Save" }));
    expect(await within(region).findByRole("alert")).toBeDefined();
    expect(box.value).toBe("mine");
  });

  test("a plugin's skill is read-only: no Save, and its box takes no typing", async () => {
    const region = await pane();
    fireEvent.click(await within(region).findByRole("button", { name: "kit:tool" }));
    await within(region).findByRole("heading", { name: "Tool" });
    expect(within(region).queryByRole("button", { name: "Save" })).toBeNull();
    fireEvent.click(within(region).getByRole("button", { name: "Text" }));
    expect((within(region).getByRole("textbox") as HTMLTextAreaElement).readOnly).toBe(true);
  });

  test("core is told the unsaved text, and nothing as a clean pane closes", async () => {
    const region = await pane();
    await openStyle(region);
    fireEvent.click(within(region).getByRole("button", { name: "run.sh" }));
    const box = await within(region).findByRole("textbox", { name: "run.sh of style" });
    fireEvent.change(box, { target: { value: "unsaved" } });
    fireEvent.blur(box);
    const told = () => fake.calls.filter((c) => c.startsWith("skillsEditor")).join("\n");
    expect(told()).toContain('"text":"unsaved"');
    fireEvent.change(box, { target: { value: "echo hi" } });
    cleanup();
    expect(fake.calls.at(-1)).toBe(`skillsEditor ${PROJECT} null`);
  });

  // 7b.20 item 195: a long name hid the star at its end, so an unsaved file's name is coloured.
  test("a file with unsaved text has its name coloured and said, with no star", async () => {
    const region = await pane();
    await openStyle(region);
    fireEvent.click(within(region).getByRole("button", { name: "run.sh" }));
    fireEvent.change(await within(region).findByRole("textbox", { name: "run.sh of style" }), { target: { value: "unsaved" } });
    const file = await within(region).findByRole("button", { name: "run.sh, unsaved" });
    expect(file.classList.contains("unsaved")).toBe(true);
    expect(file.textContent).toBe("run.sh");
    const clean = within(region).getByRole("button", { name: "SKILL.md" });
    expect(clean.classList.contains("unsaved")).toBe(false);
    const at = notesCss.indexOf(".skills-file.unsaved");
    expect(notesCss.slice(at, notesCss.indexOf("}", at))).toContain("color: var(--honey-text)");
  });

  test("Close asks first over unsaved text, and Discard lets it go", async () => {
    const region = await pane();
    await openStyle(region);
    fireEvent.click(within(region).getByRole("button", { name: "run.sh" }));
    fireEvent.change(await within(region).findByRole("textbox", { name: "run.sh of style" }), { target: { value: "unsaved" } });
    await waitFor(() => expect(useHive.getState().skillsDirty).toBe(true));
    act(() => useHive.getState().closeSkills(false));
    expect(useHive.getState().skillsOpen).toBe(PROJECT);
    fireEvent.click(await within(region).findByRole("button", { name: "Discard" }));
    expect(useHive.getState().skillsOpen).toBeNull();
  });

  test("a change accepted on a card arrives unsaved in the file it names, one Undo from what was there", async () => {
    await useHive.getState().start();
    const region = await pane();
    await within(region).findByRole("button", { name: "style" });
    act(() => fake.emitSkillEdit({ project: PROJECT, file: { scope: "global", skill: "style", path: "run.sh" }, text: "from a card" }));
    const box = (await within(region).findByRole("textbox", { name: "run.sh of style" })) as HTMLTextAreaElement;
    await waitFor(() => expect(box.value).toBe("from a card"));
    expect(fake.calls.filter((c) => c.startsWith("skillSave"))).toEqual([]);
    fireEvent.click(within(region).getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(box.value).toBe("echo hi"));
  });

  describe("a file in colour", () => {
    /** `path` of a skill of its own, shown as text. */
    async function shown(path: string, text: string) {
      fake.skills = [{ scope: "global", name: "code", description: null, folder: "C:\\c", files: ["SKILL.md", path], more: false }];
      fake.skillFiles["global/code/SKILL.md"] = { text: "# Code", path: "C:\\c\\SKILL.md", version: "1" };
      fake.skillFiles[`global/code/${path}`] = { text, path: `C:\\c\\${path}`, version: "1" };
      const region = await pane();
      fireEvent.click(await within(region).findByRole("button", { name: "code" }));
      fireEvent.click(await within(region).findByRole("button", { name: path }));
      const box = (await within(region).findByRole("textbox", { name: `${path} of code` })) as HTMLTextAreaElement;
      return { box, layer: region.querySelector<HTMLElement>(".claude-md-colors") };
    }

    test("a .py file is coloured under a clear box, letter for letter what the box holds", async () => {
      const text = "def run(a):\n    return 'x' # <b>\n";
      const { box, layer } = await shown("run.py", text);
      expect(layer?.querySelector(".hljs-keyword")?.textContent).toBe("def");
      expect(layer?.querySelector("b")).toBeNull();
      expect(layer?.textContent).toBe(`${text}\n`);
      expect(box.className).toContain("painted");
      expect(box.value).toBe(text);
      expect(rule(notesCss, ".claude-md-text.painted")).toContain("color: transparent");
      expect(rule(notesCss, ".claude-md-text.painted")).toContain("caret-color: var(--text)");
    });

    test("typing colours what was typed", async () => {
      const { box } = await shown("run.py", "a = 1\n");
      fireEvent.change(box, { target: { value: "import os\n" } });
      const layer = document.querySelector(".claude-md-colors");
      expect(layer?.querySelector(".hljs-keyword")?.textContent).toBe("import");
    });

    test("a file of no language keeps the box's own text, or it could not be read", async () => {
      const { box, layer } = await shown("notes.txt", "plain words");
      expect(layer).toBeNull();
      expect(box.className).not.toContain("painted");
    });

    test("a file too long to colour keeps the box's own text too", async () => {
      const { box, layer } = await shown("big.py", "x = 1\n".repeat(HIGHLIGHT_MAX));
      expect(layer).toBeNull();
      expect(box.className).not.toContain("painted");
    });

    test("the layer scrolls with the box", async () => {
      const { box, layer } = await shown("run.py", "a = 1\n");
      box.scrollTop = 40;
      fireEvent.scroll(box);
      expect(layer!.scrollTop).toBe(40);
    });

    test("an extension names its language, whatever its case, and a dotfile or a bare name none", () => {
      expect(languageOfFile("scripts/a.PY")).toBe("python");
      expect(languageOfFile("a.ps1")).toBe("powershell");
      expect(languageOfFile("a.tar.yml")).toBe("yaml");
      for (const none of ["Makefile", ".py", "scripts.py/run", "a.xyz"]) expect(languageOfFile(none)).toBeNull();
    });
  });

  // Since 7b.21 item 206 the skills are a tab of the Agent Instructions room, whose one button
  // opens the tab last open beside a session, and in the Focus view only the CLAUDE.md dialog.
  test("the pane opens beside a session, not in the Focus view, which has no room for it", () => {
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" }, instructionsTab: "skills" }));
    const beside = render(<InstructionsButton project={PROJECT} />);
    fireEvent.click(screen.getByRole("button", { name: "Agent Instructions" }));
    expect(useHive.getState().skillsOpen).toBe(PROJECT);
    beside.unmount();
    act(() => useHive.setState({ skillsOpen: null, view: { kind: "focus", project: PROJECT } as never }));
    render(<InstructionsButton project={PROJECT} />);
    fireEvent.click(screen.getByRole("button", { name: "Agent Instructions" }));
    expect(useHive.getState().skillsOpen).toBeNull();
    expect(useHive.getState().claudeMdOpen).toBe(PROJECT);
  });

  test("the two panes share one room, and it covers the preview page", () => {
    act(() => useHive.getState().openClaudeMd(PROJECT));
    act(() => useHive.getState().openSkills(PROJECT));
    expect(useHive.getState().claudeMdOpen).toBeNull();
    expect(previewCovered(useHive.getState())).toBe(true);
    act(() => useHive.getState().openClaudeMd(PROJECT));
    expect(useHive.getState().skillsOpen).toBeNull();
  });

  test("a card on a skill's script says a skill can run it, and one on its prose does not", () => {
    const card = (path: string) =>
      ({
        requestId: "r",
        project: PROJECT,
        sinceMs: 0,
        summary: "Changes b.",
        change: { kind: "skill", file: { scope: "global", skill: "style", path }, whole: true, what: "the whole of", before: "a", after: "b", start: 0 },
      }) as ProposalCard;
    const script = render(<ProposalRow session="s" card={card("run.sh")} />);
    expect(screen.getByText(/Change the whole of run\.sh of the global skill style\?/)).toBeDefined();
    expect(screen.getByText(/A skill can run this file/)).toBeDefined();
    script.unmount();
    render(<ProposalRow session="s" card={card("SKILL.md")} />);
    expect(screen.queryByText(/A skill can run this file/)).toBeNull();
  });
});

describe("item 175: a code block's Run", () => {
  test("stands one code line high in pixels, not in the ems of its own smaller font", () => {
    const line = rule(chatCss, ".code-block pre");
    expect(line).toContain("font-size: 12.5px");
    expect(line).toContain("line-height: 1.65");
    expect(rule(chatCss, ".code-runs")).toContain("--code-line: calc(12.5px * 1.65)");
    expect(rule(chatCss, ".code-run-none")).toContain("height: var(--code-line)");
  });

  test("is not drawn in the faintest text", () => {
    expect(rule(chatCss, "\n.code-run").match(/color: var\(--([a-z-]+)\)/)?.[1]).toBe("text-muted");
  });
});

// Since 7b.36 the pane takes the side panes' one width (the user's choice, 2026-11-25), so switching
// panes never moves the divider; its own least width stays.
describe("item 174: the CLAUDE.md pane's divider", () => {
  const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 0, height: 0, x: left, y: 0, toJSON: () => ({}) });
  const widths = () => fake.calls.filter((c) => c.startsWith("setPreviewWidth"));
  const share = (pane: HTMLElement) => pane.style.getPropertyValue("--preview-width");

  async function pane(px = 460) {
    // The view first: a move to a place opens what that place kept (items 190, 193).
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    render(
      <div>
        <main />
        <ClaudeMdPane project={PROJECT} name="p" session="s" />
      </div>,
    );
    const section = await screen.findByRole("region", { name: "CLAUDE.md for p" });
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(1000 - px, px));
    vi.spyOn(section.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 1000 - px));
    vi.spyOn(section.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    return { section, grip: screen.getByRole("separator", { name: "Agent Instructions width" }) };
  }

  test("opens at the side panes' default, and the stylesheet takes that width", async () => {
    const { section } = await pane();
    expect(share(section)).toBe(`${PREVIEW_WIDTH_DEFAULT / 10}%`);
    expect(rule(notesCss, ".claude-md-pane")).toContain("max(380px, var(--preview-width))");
  });

  test("opens at the width the other side panes were left at", async () => {
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, previewWidth: 520 } }));
    const { section } = await pane();
    expect(share(section)).toBe("52%");
  });

  test("a drag moves it as it goes and keeps the width at its end", async () => {
    const { section, grip } = await pane();
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 400 });
    expect(share(section)).toBe("60%");
    expect(widths()).toEqual([]);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    expect(widths()).toEqual(["setPreviewWidth 600"]);
    await waitFor(() => expect(fake.settingsState.previewWidth).toBe(600));
    expect(fake.calls.some((c) => c.startsWith("setClaudeMdWidth"))).toBe(false);
  });

  test("it keeps its own least width and the conversation's", async () => {
    const { grip } = await pane();
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 990 });
    expect(widths()).toEqual(["setPreviewWidth 380"]);
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 10 });
    expect(widths()).toEqual(["setPreviewWidth 380", "setPreviewWidth 640"]);
  });

  test("a double click puts the default back, and Left moves it from the keyboard", async () => {
    const { grip } = await pane();
    fireEvent.doubleClick(grip);
    expect(widths()).toEqual(["setPreviewWidth null"]);
    fireEvent.keyDown(grip, { key: "ArrowLeft" });
    expect(widths()).toEqual(["setPreviewWidth null", "setPreviewWidth 480"]);
  });
});
