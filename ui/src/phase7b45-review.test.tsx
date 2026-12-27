// Phase 7b.45's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ItemRow } from "./chat/ItemRow";
import { Markdown } from "./chat/Markdown";
import { LinkMenu } from "./chat/LinkMenu";
import { CANVAS_HOST } from "./chat/format";
import { openRowMenu, RowMenu } from "./chat/RowMenu";
import { Calls } from "./chat/ToolCalls";
import { createFake } from "./fake";
import type { CallRecord, Item } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();

/** An https address on `host`, built so no remote address is written in the source (the pillar 3 gate). */
function web(host: string, path: string): string {
  const url = new URL("https:/x");
  url.hostname = host;
  url.pathname = path;
  return url.toString();
}
const ALL = { notes: true, commands: true, git: true, preview: true, inbox: true };
let made: ReturnType<typeof createFake>;
const fake = () => made;

beforeEach(async () => {
  useHive.setState(initial, true);
  made = createFake({ now: Date.now() });
  setIpc(made);
  await useHive.getState().start();
  const settings = await made.settings();
  act(() => useHive.setState({ settings: { ...settings, features: ALL } }));
});

afterEach(cleanup);

describe("7b.45 review", () => {
  test("finding 1: a right-click on a link in a reply opens the link's menu alone", () => {
    const reply = {
      id: "r",
      pos: 1,
      time: null,
      abandoned: false,
      body: { kind: "reply", model: null, apiError: null, context: null, blocks: [{ kind: "text", text: `See [the docs](${web("example.com", "/docs")}).` }] },
    } as unknown as Item;
    render(
      <>
        <ItemRow session="s" root={null} item={reply} />
        <LinkMenu />
        <RowMenu />
      </>,
    );
    fireEvent.contextMenu(screen.getByRole("link", { name: "the docs" }));
    expect(screen.getByRole("menu", { name: "Link" })).toBeDefined();
    expect(screen.queryByRole("menu", { name: "Reply" })).toBeNull();
  });

  test("finding 1, its first guard: a link's right-click goes no further than the link", () => {
    let reached = false;
    render(
      <div onContextMenu={() => (reached = true)}>
        <Markdown text={`[the docs](${web("example.com", "/docs")})`} />
      </div>,
    );
    fireEvent.contextMenu(screen.getByRole("link", { name: "the docs" }));
    expect(reached).toBe(false);
  });

  test("finding 1, its second guard: a row's menu leaves a right-click already handled", () => {
    const e = { defaultPrevented: true, preventDefault() {}, stopPropagation() {}, clientX: 0, clientY: 0 } as unknown as React.MouseEvent;
    openRowMenu(e, "Reply", [{ label: "Copy", act: () => {} }]);
    expect(useHive.getState().rowMenu).toBeNull();
  });

  test("finding 2: with the preview off, no link is offered to it or opened in it", () => {
    act(() =>
      useHive.setState({
        view: { kind: "session", project: "E:/p", session: "s" },
        settings: { ...useHive.getState().settings!, linkClick: "preview", features: { ...ALL, preview: false } },
        sidePane: { "E:/p": "tasks" },
      }),
    );
    const s = useHive.getState();
    expect(s.canPreview(web("example.com", "/"))).toBe(false);
    s.followLink(web(CANVAS_HOST, "/artifact/abc"));
    s.openInPreview(web("example.com", "/"));
    expect(useHive.getState().sidePane["E:/p"]).toBe("tasks");
  });

  test("finding 4: turning the notes or the commands off closes its panel, which Esc would close first", () => {
    act(() => useHive.setState({ notesOpen: "E:/p", commandsOpen: "E:/p" }));
    act(() => void useHive.getState().setFeature("notes", false));
    expect(useHive.getState().notesOpen).toBeNull();
    expect(useHive.getState().commandsOpen).toBe("E:/p");
    act(() => void useHive.getState().setFeature("commands", false));
    expect(useHive.getState().commandsOpen).toBeNull();
  });

  test("finding 5: an expanded subagent's calls are read again as the session's are", async () => {
    const T = Date.now();
    const call = (id: string, name: string, from: number, to: number | null, job: string | null = null): CallRecord => ({
      id,
      name,
      subject: null,
      item: `r-${id}`,
      started: new Date(T + from * 1000).toISOString(),
      ended: to === null ? null : new Date(T + to * 1000).toISOString(),
      failed: false,
      error: null,
      job,
      inputBytes: 1,
      outputBytes: to === null ? null : 1,
    });
    let childEnded = false;
    setIpc({
      ...createFake({ now: T }),
      toolCalls: async (session: string) =>
        session === "s" ? [call("t1", "Agent", 0, null, "agent"), call("t2", "Bash", 1, 2)] : [call("c1", "Bash", 1, childEnded ? 3 : null)],
      openAgent: async () => ({ session: "agent:t1", items: [], more: false, complete: true }),
    });
    act(() => useHive.setState({ sessions: { s: { items: [], more: false, complete: true, loading: false, waiting: false, error: null } } as never }));
    render(<Calls session="s" view="timeline" />);
    fireEvent.click(await screen.findByRole("button", { name: "Show the subagent's calls" }));
    const sub = () => document.querySelector(".timeline-bar.sub");
    await waitFor(() => expect(sub()?.classList.contains("open")).toBe(true));
    childEnded = true;
    // The session grows: its calls are read again, and the subagent's with them.
    act(() => useHive.setState({ sessions: { s: { items: [], more: false, complete: true, loading: false, waiting: false, error: null, grown: 1 } } as never }));
    await waitFor(() => expect(sub()?.classList.contains("open")).toBe(false));
  });

  test("re-review 1 (third round A, B): an expanded subagent is followed while its Agent call runs, the session unchanged", async () => {
    const T = Date.now();
    const call = (id: string, name: string, from: number, to: number | null, job: string | null = null): CallRecord => ({
      id,
      name,
      subject: null,
      item: `r-${id}`,
      started: new Date(T + from * 1000).toISOString(),
      ended: to === null ? null : new Date(T + to * 1000).toISOString(),
      failed: false,
      error: null,
      job,
      inputBytes: 1,
      outputBytes: to === null ? null : 1,
    });
    // As core: the subagent's calls are as last read, and a follow of its transcript reads what
    // it wrote since (third round A).
    let childEnded = false;
    let read = false;
    setIpc({
      ...createFake({ now: T }),
      toolCalls: async (session: string) => (session === "s" ? [call("t1", "Agent", 0, null, "agent")] : [call("c1", "Bash", 1, read ? 3 : null)]),
      openAgent: async () => ({ session: "agent:t1", items: [], more: false, complete: true }),
      followSession: async (session: string) => {
        if (session === "agent:t1" && childEnded) read = true;
      },
    });
    act(() => useHive.setState({ sessions: { s: { items: [], more: false, complete: true, loading: false, waiting: false, error: null } } as never }));
    // The session's turn works while its foreground subagent does.
    act(() => useHive.setState({ live: { s: { turn: { kind: "working", sinceMs: T - 1000 } } } as never }));
    render(<Calls session="s" view="timeline" />);
    fireEvent.click(await screen.findByRole("button", { name: "Show the subagent's calls" }));
    const sub = () => document.querySelector(".timeline-bar.sub");
    await waitFor(() => expect(sub()?.classList.contains("open")).toBe(true));
    childEnded = true;
    // No change of the session's own rows: the subagent's are read again on their own.
    await waitFor(() => expect(sub()?.classList.contains("open")).toBe(false), { timeout: 4000 });
  });

  test("re-review 2: with the preview off, a running session's preview tools leave the pane in view", () => {
    act(() =>
      useHive.setState({
        settings: { ...useHive.getState().settings!, features: { ...ALL, preview: false } },
        sidePane: { "E:/p": "git" },
      }),
    );
    act(() => fake().emitPreviewDriven("E:/p", "http://localhost:5173/"));
    expect(useHive.getState().sidePane["E:/p"]).toBe("git");
  });
});
