// Phase 7b.40: chat sessions, and the git pane's History read deferred from 7b.37.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { CHAT_DEFAULT, createFake, type Fake } from "./fake";
import { addSpends } from "./chrome/Spend";
import { HandoffDialog } from "./chat/Handoff";
import { keep, MEASURED_KEPT } from "./chat/Transcript";
import type { Item } from "./generated/core";
import { isChat } from "./chats";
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

afterEach(cleanup);

const OLD_CHATS = "D:\\old chats";

/** Two chats in the default folder and one in a folder chats used before. */
function withChats() {
  const now = Date.now();
  const summary = (id: string, title: string, at: number) => ({ id, title, lastPrompt: null, modifiedMs: at, live: "notLive" as const });
  fake.state.chat = {
    folder: CHAT_DEFAULT,
    folders: [
      { key: CHAT_DEFAULT, path: CHAT_DEFAULT, lastActiveMs: now - 1_000, sessions: [summary("chat-new", "Plan a recipe app", now - 1_000), summary("chat-mid", "A WebView2 question", now - 5_000)], live: 0, busy: 0, unsaved: 0 },
      { key: OLD_CHATS, path: OLD_CHATS, lastActiveMs: now - 9_000, sessions: [summary("chat-old", "Tauri memory", now - 9_000)], live: 0, busy: 0, unsaved: 0 },
    ],
  };
}

describe("chat sessions", () => {
  test("Ctrl+Shift+N starts a chat in the chat folder, in plan mode, with Chat's own header", async () => {
    render(<App />);
    await findTile("cinder");
    fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
    const view = useHive.getState().view;
    expect(view.kind).toBe("session");
    if (view.kind !== "session") return;
    expect(view.project).toBe(CHAT_DEFAULT);
    expect(useHive.getState().drafts[view.session]?.cwd).toBe(CHAT_DEFAULT);
    expect(useHive.getState().choices[view.session]?.mode).toBe("plan");
    expect(await screen.findByRole("heading", { name: "Chat" })).toBeTruthy();
    const head = document.querySelector(".project-head") as HTMLElement;
    expect(within(head).getByRole("button", { name: "Agent Instructions" })).toBeTruthy();
    expect(within(head).getByRole("button", { name: "Preview" })).toBeTruthy();
    for (const gone of ["Notes", "Commands", "Active agents", "Git", "Focus project"]) {
      expect(within(head).queryByRole("button", { name: gone })).toBeNull();
    }
    // No terminal and no project files: a chat folder holds no project.
    expect(screen.queryByRole("region", { name: /terminal/i })).toBeNull();
    expect(screen.queryByRole("region", { name: /project files/i })).toBeNull();
  });

  test("a new chat ignores a Codex default model and the default mode", async () => {
    render(<App />);
    await findTile("cinder");
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, defaultMode: "acceptEdits", defaultModel: "codex:gpt-5" } }));
    let id: string | null = null;
    act(() => {
      id = useHive.getState().newChat();
    });
    expect(id).not.toBeNull();
    expect(useHive.getState().choices[id!]?.mode).toBe("plan");
    expect(useHive.getState().choices[id!]?.model).toBeNull();
    expect(useHive.getState().drafts[id!]?.engine).toBeUndefined();
    // A project's new session keeps the defaults.
    let other: string | null = null;
    act(() => {
      other = useHive.getState().newSession("E:\\dev\\cinder", "E:\\dev\\cinder");
    });
    expect(useHive.getState().choices[other!]?.mode).toBeNull();
    expect(useHive.getState().drafts[other!]?.engine).toBe("codex");
  });

  test("the rail's Chat opens the newest chat, whose tabs hold every chat folder's chats", async () => {
    withChats();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    const chat = screen.getByRole("group", { name: "Chat" });
    fireEvent.click(within(chat).getByRole("button", { name: /^Chat/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project: CHAT_DEFAULT, session: "chat-new" }));
    const tabs = await screen.findByRole("tablist");
    for (const title of ["Plan a recipe app", "A WebView2 question", "Tauri memory"]) {
      expect(within(tabs).getByText(title)).toBeTruthy();
    }
    // The chat is no project: no tile for its folder in the rail's project groups.
    expect(screen.queryByRole("button", { name: /^chat\b/ })).toBeNull();
    expect(isChat(useHive.getState().overview, OLD_CHATS)).toBe(true);
    expect(isChat(useHive.getState().overview, "E:\\dev\\cinder")).toBe(false);
  });

  test("a chat in a folder chats used before resumes in that folder", async () => {
    withChats();
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession(OLD_CHATS, "chat-old"));
    await screen.findByRole("heading", { name: "Chat" });
    const real = fake.send.bind(fake);
    let sent: Parameters<typeof fake.send>[0] | null = null;
    fake.send = async (target, message) => {
      sent = target;
      return real(target, message);
    };
    await act(() => useHive.getState().send("chat-old", "And the memory?", []));
    expect(sent).toMatchObject({ session: "chat-old", cwd: OLD_CHATS, start: { kind: "resume" } });
  });

  test("with no chats yet, the rail's Chat starts one", async () => {
    render(<App />);
    await findTile("cinder");
    const chat = screen.getByRole("group", { name: "Chat" });
    fireEvent.click(within(chat).getByRole("button", { name: /^Chat/ }));
    const view = useHive.getState().view;
    expect(view).toMatchObject({ kind: "session", project: CHAT_DEFAULT });
  });

  test("Settings points new chats at another folder and lists the earlier one", async () => {
    render(<App />);
    await findTile("cinder");
    const problem = await act(() => useHive.getState().setChatFolder("D:\\notes\\chats"));
    expect(problem).toBeNull();
    expect(useHive.getState().overview?.chat.folder).toBe("D:\\notes\\chats");
    expect(useHive.getState().settings?.chatFoldersBefore).toEqual([CHAT_DEFAULT]);
    act(() => useHive.getState().setSettingsOpen(true));
    act(() => useHive.getState().setSettingsSection("projects"));
    expect(await screen.findByText("D:\\notes\\chats")).toBeTruthy();
    expect(within(screen.getByRole("list", { name: "Earlier chat folders" })).getByText(CHAT_DEFAULT)).toBeTruthy();
    // A project's folder is refused, with core's reason shown.
    const refused = await act(() => useHive.getState().setChatFolder("E:\\dev\\cinder"));
    expect(refused).toContain("is a project's folder");
  });

  /** A chat open on screen, its rows read. */
  async function inChat() {
    withChats();
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
    await screen.findByRole("heading", { name: "Chat" });
    const menus = await screen.findAllByRole("button", { name: "Message actions" });
    return menus.at(-1)!;
  }

  test("a project's reply has no menu", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    expect(screen.queryByRole("button", { name: "Message actions" })).toBeNull();
  });

  test("a chat's reply has the menu: Start in project, Save to project notes", async () => {
    const menu = await inChat();
    fireEvent.click(menu);
    const list = screen.getByRole("menu", { name: "Message actions" });
    expect(within(list).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Start in project...", "Save to project notes..."]);
  });

  test("Start in project opens a session there with the reply in its box, unsent", async () => {
    const menu = await inChat();
    const reply = menu.closest(".reply")!.querySelector(".reply-body")!.textContent!;
    fireEvent.click(menu);
    fireEvent.click(screen.getByRole("menuitem", { name: "Start in project..." }));
    const picker = screen.getByRole("dialog", { name: "Start in project" });
    fireEvent.change(within(picker).getByRole("textbox", { name: "Filter projects" }), { target: { value: "cind" } });
    fireEvent.click(within(picker).getByRole("button", { name: "Open session" }));
    const view = useHive.getState().view;
    expect(view).toMatchObject({ kind: "session", project: "E:\\dev\\cinder" });
    if (view.kind !== "session") return;
    expect(useHive.getState().drafts[view.session]?.cwd).toBe("E:\\dev\\cinder");
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
    expect(box.value.length).toBeGreaterThan(0);
    expect(reply).toContain(box.value.split("\n")[0]!);
    expect(fake.calls.some((c) => c.startsWith("send "))).toBe(false);
    const banner = screen.getByRole("note");
    expect(banner.textContent).toContain('From the chat "Plan a recipe app"');
    fireEvent.click(within(banner).getByRole("button", { name: "Open the chat" }));
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: CHAT_DEFAULT, session: "chat-new" });
  });

  test("Save to project notes shows the notes with the reply after them, and saves only on Save", async () => {
    const menu = await inChat();
    await act(() => useHive.getState().saveNotes("E:\\dev\\cinder", "# Where it stands", ""));
    fake.calls.length = 0;
    fireEvent.click(menu);
    fireEvent.click(screen.getByRole("menuitem", { name: "Save to project notes..." }));
    const picker = screen.getByRole("dialog", { name: "Save to project notes" });
    fireEvent.change(within(picker).getByRole("textbox", { name: "Filter projects" }), { target: { value: "cinder" } });
    fireEvent.click(within(picker).getByRole("button", { name: "Open notes" }));
    const dialog = screen.getByRole("dialog", { name: "Save to cinder's notes" });
    const text = within(dialog).getByRole<HTMLTextAreaElement>("textbox", { name: "cinder's notes" });
    expect(text.value.startsWith("# Where it stands\n\n")).toBe(true);
    expect(text.value.length).toBeGreaterThan("# Where it stands\n\n".length);
    // Cancel writes nothing.
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(fake.calls.filter((c) => c.startsWith("setNotes"))).toEqual([]);
    // Again, and Save: the notes and the reply, as shown.
    fireEvent.click(menu);
    fireEvent.click(screen.getByRole("menuitem", { name: "Save to project notes..." }));
    fireEvent.change(within(screen.getByRole("dialog")).getByRole("textbox", { name: "Filter projects" }), { target: { value: "cinder" } });
    fireEvent.click(screen.getByRole("button", { name: "Open notes" }));
    const again = screen.getByRole("dialog", { name: "Save to cinder's notes" });
    const shown = within(again).getByRole<HTMLTextAreaElement>("textbox", { name: "cinder's notes" }).value;
    fireEvent.click(within(again).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(fake.calls.filter((c) => c.startsWith("setNotes"))).toEqual([`setNotes E:\\dev\\cinder ${JSON.stringify(shown)} ""`]);
  });

  test("the chats' spend adds up every folder's", () => {
    const one = { spend: { micros: 2_000_000, models: [{ model: "opus", micros: 2_000_000, input: 10, output: 5, cacheRead: 1, cacheCreation: 0 }], counted: 2, leftOut: 0 }, sessions: [] };
    const two = { spend: { micros: 500_000, models: [{ model: "opus", micros: 500_000, input: 3, output: 1, cacheRead: 0, cacheCreation: 2 }], counted: 1, leftOut: 1 }, sessions: [] };
    const both = addSpends([one, two]);
    expect(both.spend.micros).toBe(2_500_000);
    expect(both.spend.counted).toBe(3);
    expect(both.spend.leftOut).toBe(1);
    expect(both.spend.models).toEqual([{ model: "opus", micros: 2_500_000, input: 13, output: 6, cacheRead: 1, cacheCreation: 2 }]);
  });
});

// The 7b.40 review's findings, each test named for the one it pins.
describe("7b.40 review", () => {
  /** A chat on screen with Start in project's picker open. */
  async function pickerOpen() {
    withChats();
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
    await screen.findByRole("heading", { name: "Chat" });
    fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Start in project..." }));
    return screen.getByRole("dialog", { name: "Start in project" });
  }

  test("1: Esc closes the picker first, wherever the focus is, and a view change closes it", async () => {
    const picker = await pickerOpen();
    // A click on a project's row leaves the focus outside the dialog's own key handler.
    fireEvent.click(within(picker).getAllByRole("option")[0]!);
    act(() => (document.activeElement as HTMLElement | null)?.blur());
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "chat-new" });
    fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Start in project..." }));
    expect(useHive.getState().chatHandoff).not.toBeNull();
    act(() => useHive.getState().back());
    expect(useHive.getState().chatHandoff).toBeNull();
  });

  test("2: a chat stays on Claude: a Codex model is refused, and plan mode stays", async () => {
    render(<App />);
    await findTile("cinder");
    let id: string | null = null;
    act(() => {
      id = useHive.getState().newChat();
    });
    act(() => useHive.getState().setModel(id!, "codex:gpt-5"));
    expect(useHive.getState().drafts[id!]?.engine).toBeUndefined();
    expect(useHive.getState().choices[id!]?.mode).toBe("plan");
    expect(useHive.getState().error).toContain("A chat runs on Claude");
  });

  test("4: a folder core took but could not save still shows, and new chats start there", async () => {
    render(<App />);
    await findTile("cinder");
    const real = fake.setChatFolder.bind(fake);
    fake.setChatFolder = async (folder) => {
      await real(folder);
      throw "the folder holds until Hive closes, but was not saved: access denied";
    };
    const problem = await act(() => useHive.getState().setChatFolder("D:\\chats"));
    expect(problem).toContain("was not saved");
    expect(useHive.getState().overview?.chat.folder).toBe("D:\\chats");
    expect(useHive.getState().settings?.chatFolder).toBe("D:\\chats");
  });

  test("RR1: Continue on another model from a chat refuses a Codex model and starts nothing", async () => {
    withChats();
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
    await screen.findByRole("heading", { name: "Chat" });
    const drafts = Object.keys(useHive.getState().drafts).length;
    fake.calls.length = 0;
    const went = await act(() => useHive.getState().continueOn("chat-new", "The plan so far", "codex:gpt-5"));
    expect(went).toBe(false);
    expect(Object.keys(useHive.getState().drafts).length).toBe(drafts);
    expect(fake.calls.some((c) => c.startsWith("send "))).toBe(false);
    expect(useHive.getState().error).toContain("A chat runs on Claude");
  });

  test("RR2: a chat's model picker lists no Codex model; a project's does", async () => {
    render(<App />);
    await findTile("cinder");
    act(() => {
      useHive.getState().newChat();
    });
    await act(async () => {
      fireEvent.focus(await screen.findByRole("textbox", { name: "Message" }));
      fireEvent.focus(screen.getByRole("combobox", { name: "Model" }));
    });
    expect(screen.getByRole("combobox", { name: "Model" }).querySelector("optgroup[label=Codex]")).toBeNull();
    // A chat reads no Codex model, so a failed read never speaks over its picker (third round).
    expect(fake.calls).not.toContain("codexModels");
    act(() => {
      useHive.getState().newSession("E:\\dev\\cinder", "E:\\dev\\cinder");
    });
    await act(async () => {
      fireEvent.focus(await screen.findByRole("textbox", { name: "Message" }));
    });
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Model" }).querySelector("optgroup[label=Codex]")).not.toBeNull());
  });

  test("RR1: a chat's Continue on another model dialog lists no Codex model", async () => {
    const overview = await fake.overview();
    act(() => useHive.setState({ overview }));
    let from = "";
    act(() => {
      from = useHive.getState().newChat()!;
    });
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const asked = useHive.getState().handoff!;
    const prompt = { id: `line:${asked.uuid}`, pos: 0, time: null, abandoned: false, body: { kind: "prompt", text: asked.asked, attachments: [], queued: false } } as unknown as Item;
    const reply = { id: "reply:r", pos: 1, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: [{ kind: "text", text: "Goal: ship." }] } } as unknown as Item;
    act(() =>
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [from]: { items: [prompt, reply], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    await screen.findByLabelText("Handoff");
    await waitFor(() => expect(useHive.getState().codexModels).not.toBeNull());
    const picker = screen.getByLabelText<HTMLSelectElement>("Continue on");
    expect(picker.querySelector("optgroup[label=Codex]")).toBeNull();
  });

  test("5: a chat of an earlier folder opens under that folder's key", async () => {
    withChats();
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
    const tabs = await screen.findByRole("tablist");
    fireEvent.click(within(tabs).getByText("Tauri memory"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project: OLD_CHATS, session: "chat-old" }));
  });
});

// The switch's budget (7b.40 close): a switch built the rail again each way, and drew a session's
// rows twice as it measured them.
describe("a switch between the hive and a session", () => {
  test("keeps the one rail, hidden only in the Focus view", async () => {
    render(<App />);
    await findTile("cinder");
    const rail = screen.getByRole("navigation", { name: "Projects" });
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    expect(screen.getByRole("navigation", { name: "Projects" })).toBe(rail);
    expect(within(rail).getByRole("button", { name: /^cinder.*current/ })).toBeTruthy();
    act(() => useHive.getState().back());
    expect(screen.getByRole("navigation", { name: "Projects" })).toBe(rail);
    act(() => useHive.getState().openFocus("E:\\dev\\cinder"));
    expect(screen.queryByRole("navigation", { name: "Projects" })).toBeNull();
    expect(rail.hidden).toBe(true);
  });

  test("a filter typed in the rail goes with a change of view, as the rails of each view's did", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    if (!useHive.getState().settings?.railOpen) act(() => void useHive.getState().setRailOpen(true));
    const box = await screen.findByRole("searchbox", { name: "Filter projects" });
    fireEvent.change(box, { target: { value: "atl" } });
    expect((screen.getByRole("searchbox", { name: "Filter projects" }) as HTMLInputElement).value).toBe("atl");
    act(() => useHive.getState().back());
    expect((screen.getByRole("searchbox", { name: "Filter projects" }) as HTMLInputElement).value).toBe("");
  });

  test("keeps the rows' measures of the newest sessions only", () => {
    let kept: string[] = [];
    for (let i = 0; i <= MEASURED_KEPT; i++) kept = keep(`s${i}`, []);
    expect(kept).toHaveLength(MEASURED_KEPT);
    expect(kept[0]).toBe("s1");
    // One opened again is the newest, so it is kept the longest.
    kept = keep("s1", []);
    expect(kept.at(-1)).toBe("s1");
    expect(kept[0]).toBe("s2");
  });
});

// Deferred from 7b.37: a failed read of a commit's details took the History's alert, which hid
// the commit list, and the pane's refresh never read that commit's details again.
describe("the git pane's History", () => {
  test("a failed commit read keeps the list, and the refresh reads the commit again", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    const real = fake.gitCommitDetail.bind(fake);
    fake.gitCommitDetail = async () => {
      fake.gitCommitDetail = real;
      throw "fatal: unable to read tree: the repository is locked";
    };
    fireEvent.click(within(pane).getByRole("tab", { name: /^History/ }));
    expect(await within(pane).findByText(/the repository is locked/)).toBeTruthy();
    expect(within(pane).getByRole("list", { name: "Commits" })).toBeTruthy();
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    expect(await within(pane).findByText("The body.")).toBeTruthy();
    expect(within(pane).queryByText(/the repository is locked/)).toBeNull();
  });

  // 7b.40 review finding 8: another commit picked while its read is on its way shows no error of
  // the one before.
  test("a failed commit's error goes as soon as another commit is picked", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fake.gitCommitDetail = async (_root, sha) => {
      if (sha.startsWith("57942b5")) throw "fatal: unable to read tree: the repository is locked";
      return new Promise(() => {});
    };
    fireEvent.click(within(pane).getByRole("tab", { name: /^History/ }));
    expect(await within(pane).findByText(/the repository is locked/)).toBeTruthy();
    fireEvent.click(within(pane).getByRole("button", { name: /^70ca688/ }));
    expect(within(pane).queryByText(/the repository is locked/)).toBeNull();
  });
});
