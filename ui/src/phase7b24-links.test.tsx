// Phase 7b.24, item 244: hive:// links (decided 2026-11-07). A followed link opens its session in
// Hive at its line; a session not on this disk, a line not in it, or no link of Hive's gets a card
// that says so; a hive:// link in the chat shows the session's name with the link after it, and a
// click opens it; the Settings page turns links on and off.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { Markdown } from "./chat/Markdown";
import { createFake, type Fake } from "./fake";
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

/** A session the fake has on this disk, its project and an item of its page. */
async function aSession() {
  const tile = fake.state.tiles.find((t) => t.sessions.length > 0)!;
  const session = tile.sessions[0]!;
  const page = await fake.openSession(session.id);
  const item = page.items[0]!;
  return { project: tile.key, session: session.id, title: session.title, item };
}

describe("item 244: a followed hive:// link", () => {
  test("opens its session in Hive and goes to its line", async () => {
    const { project, session, item } = await aSession();
    fake.linePlaces[`${session}/u1`] = { item: item.id, pos: item.pos };
    // The chat takes a jump at once (jumpDone), so each is recorded as it is set.
    const jumps: string[] = [];
    const stop = useHive.subscribe((now) => {
      if (now.jump) jumps.push(`${now.jump.session} ${now.jump.item}`);
    });
    render(<App />);
    await findTile(fake.state.tiles[0]!.name);
    act(() => fake.follow(`hive://session/${session}?uuid=u1`));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project, session }));
    await waitFor(() => expect(fake.calls).toContain(`locateLine ${session} u1`));
    await waitFor(() => expect(jumps).toContain(`${session} ${item.id}`));
    stop();
    expect(useHive.getState().linkCard).toBeNull();
  });

  test("one this start was given opens once the page is up", async () => {
    const { project, session } = await aSession();
    fake.follow(`hive://session/${session}`);
    render(<App />);
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project, session }));
    expect(fake.calls.filter((c) => c.startsWith("locateLine"))).toEqual([]);
  });

  test("to a session not on this disk shows a card naming the machine, with its id to copy; Esc closes it", async () => {
    render(<App />);
    await findTile(fake.state.tiles[0]!.name);
    act(() => fake.follow("hive://session/00000000-0000-0000-0000-000000000000?uuid=u1&machine=MiniServer"));
    const card = await screen.findByRole("dialog", { name: "A hive:// link" });
    expect(within(card).getByText("MiniServer")).toBeDefined();
    expect(within(card).getByText("00000000-0000-0000-0000-000000000000")).toBeDefined();
    expect(within(card).getByRole("button", { name: "Copy the session's id" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "A hive:// link" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("whose line is not in the session opens the session and says so", async () => {
    const { session } = await aSession();
    render(<App />);
    await findTile(fake.state.tiles[0]!.name);
    act(() => fake.follow(`hive://session/${session}?uuid=gone`));
    const card = await screen.findByRole("dialog", { name: "A hive:// link" });
    expect(within(card).getByText(/not in it any more/)).toBeDefined();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session });
  });

  test("that is no link of Hive's says why", async () => {
    render(<App />);
    await findTile(fake.state.tiles[0]!.name);
    act(() => fake.follow("hive://project/abc"));
    const card = await screen.findByRole("dialog", { name: "A hive:// link" });
    expect(within(card).getByText(/names no session Hive can open/)).toBeDefined();
  });
});

describe("item 244: a hive:// link in the chat", () => {
  test("shows the session's name with the link after it, bare or written as a link, and a click opens it", async () => {
    const { project, session, title } = await aSession();
    useHive.setState({ overview: fake.state });
    const link = `hive://session/${session}`;
    render(
      <>
        <Markdown text={`See ${link} for it.`} />
        <Markdown text={`[the hit](${link}?uuid=u9) and \`${link}\` in code`} />
      </>,
    );
    const shown = screen.getAllByRole("link");
    expect(shown).toHaveLength(2);
    expect(shown[0]!.textContent).toBe(`${title ?? `session ${session.slice(0, 8)}`} (${link})`);
    expect(shown[1]!.getAttribute("href")).toBe(`${link}?uuid=u9`);
    // In code it stays text.
    expect(screen.getByText(link, { selector: "code" })).toBeDefined();
    fireEvent.click(shown[0]!);
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project, session }));
    expect(fake.calls).toContain(`readLink ${link}`);
    expect(fake.calls.filter((c) => c.startsWith("openLink"))).toEqual([]);
  });
});

describe("item 244: the Settings switch", () => {
  test("turns links on and off, saying what it writes", async () => {
    render(<App />);
    await findTile(fake.state.tiles[0]!.name);
    useHive.setState({ settingsSection: "preview" });
    act(() => useHive.setState({ settingsOpen: true }));
    const box = (await screen.findByLabelText("Open hive:// links in Hive")) as HTMLInputElement;
    expect(box.checked).toBe(false);
    expect(screen.getByText(/HKCU\\Software\\Classes\\hive/)).toBeDefined();
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls).toContain("setHiveLinks true"));
    await waitFor(() => expect(box.checked).toBe(true));
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls).toContain("setHiveLinks false"));
  });
});
