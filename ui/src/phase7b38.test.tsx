// Phase 7b.38 in the UI: Antigravity sessions. The new session's picker offers Antigravity beside
// Claude and Codex while agy is on this machine: just its default model until a session has
// opened, then the lists agy gave, which Hive keeps (the user's choice of 2026-12-01). An
// Antigravity session's pickers are agy's: its models, its thinking levels and its modes. A past
// Antigravity session opens to agy's notice and Load conversation, and only that or a message
// starts its agy: the composer's focus does not.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Composer, forgetComposers } from "./chat/Composer";
import { Tabs } from "./chat/Tabs";
import { agyImageNames } from "./chat/AgyImages";
import { ItemRow } from "./chat/ItemRow";
import { CleanupDialog } from "./chrome/Cleanup";
import { agyChoice, agyOf, targetFor } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { AgyChoices, Item, Overview } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

/** agy 1.5.21's lists, as a01 recorded them (names only; agy's descriptions are not kept). */
const LISTS: AgyChoices = {
  models: [
    { value: "gemini-4-neon", name: "Gemini 4 Neon" },
    { value: "gemini-4-hydrogen", name: "Gemini 4 Hydrogen" },
  ],
  thought: [
    { value: "low", name: "Low" },
    { value: "xhigh", name: "Extra" },
  ],
  modes: [
    { value: "default", name: "Default" },
    { value: "accept-edits", name: "Accept edits" },
    { value: "plan", name: "Plan" },
  ],
};
const EMPTY: AgyChoices = { models: [], thought: [], modes: [] };

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
});

function newDraft(): string {
  let id = "";
  act(() => {
    id = useHive.getState().newSession("E:/p", "E:/p");
  });
  return id;
}

function options(name: string): (string | null)[] {
  return [...screen.getByRole("combobox", { name }).querySelectorAll("option")].map((o) => o.textContent);
}

function group(label: string): (string | null)[] {
  const found = screen.getByRole("combobox", { name: "Model" }).querySelector(`optgroup[label="${label}"]`);
  return found ? [...found.querySelectorAll("option")].map((o) => o.textContent) : [];
}

function value(name: string): string {
  return (screen.getByRole("combobox", { name }) as HTMLSelectElement).value;
}

function pick(name: string, to: string) {
  act(() => {
    fireEvent.change(screen.getByRole("combobox", { name }), { target: { value: to } });
  });
}

describe("7b.38: Antigravity in the new session's picker", () => {
  test("before any session has opened, just its default model", () => {
    act(() => useHive.setState({ agyInstalled: true, agyChoices: EMPTY }));
    render(<Composer session={newDraft()} />);
    expect(group("Antigravity")).toEqual(["Antigravity, default model"]);
  });

  test("then the models the newest session read", () => {
    act(() => useHive.setState({ agyInstalled: true, agyChoices: LISTS }));
    render(<Composer session={newDraft()} />);
    expect(group("Antigravity")).toEqual(["Antigravity, default model", "Gemini 4 Neon", "Gemini 4 Hydrogen"]);
  });

  test("not offered while agy is not on this machine", () => {
    act(() => useHive.setState({ agyInstalled: false, agyChoices: LISTS }));
    render(<Composer session={newDraft()} />);
    expect(group("Antigravity")).toEqual([]);
  });

  test("a model picked makes the draft Antigravity's; the default model is none picked", () => {
    act(() => useHive.setState({ agyInstalled: true, agyChoices: LISTS }));
    const id = newDraft();
    render(<Composer session={id} />);
    pick("Model", agyChoice("gemini-4-hydrogen"));
    expect(useHive.getState().drafts[id]?.engine).toBe("antigravity");
    expect(useHive.getState().choices[id]?.model).toBe("gemini-4-hydrogen");
    expect(value("Model")).toBe(agyChoice("gemini-4-hydrogen"));
    pick("Model", agyChoice(""));
    expect(useHive.getState().drafts[id]?.engine).toBe("antigravity");
    expect(useHive.getState().choices[id]?.model).toBeNull();
    // A Claude model takes it back to Claude.
    pick("Model", "");
    expect(useHive.getState().drafts[id]?.engine).toBeUndefined();
  });

  test("its pickers are agy's thinking levels and modes", () => {
    act(() => useHive.setState({ agyInstalled: true, agyChoices: LISTS }));
    const id = newDraft();
    render(<Composer session={id} />);
    pick("Model", agyChoice("gemini-4-neon"));
    expect(options("Effort")).toEqual(["Default thinking", "Low thinking", "Extra thinking"]);
    expect(options("Permission mode")).toEqual(["Default", "Accept edits", "Plan"]);
    pick("Permission mode", "accept-edits");
    expect(useHive.getState().choices[id]?.mode).toBe("accept-edits");
  });

  test("before its lists are known, its mode is agy's Default alone", () => {
    act(() => useHive.setState({ agyInstalled: true, agyChoices: EMPTY }));
    const id = newDraft();
    render(<Composer session={id} />);
    pick("Model", agyChoice(""));
    expect(options("Permission mode")).toEqual(["Default"]);
    expect(options("Effort")).toEqual(["Default thinking"]);
  });
});

describe("7b.38: the lists Hive keeps", () => {
  test("read at start with whether agy is here; a session's lists replace them, and a later read does not take them back", async () => {
    fake.agyLists = EMPTY;
    let answer: (lists: AgyChoices) => void = () => {};
    fake.agyChoices = () => new Promise<AgyChoices>((resolve) => (answer = resolve));
    act(() => {
      useHive.getState().start();
    });
    await vi.waitFor(() => expect(useHive.getState().agyInstalled).toBe(true));
    act(() => fake.live.emitAgyChoices(LISTS));
    expect(useHive.getState().agyChoices).toEqual(LISTS);
    await act(async () => answer(EMPTY));
    expect(useHive.getState().agyChoices).toEqual(LISTS);
  });
});

describe("7b.38: an Antigravity session's target", () => {
  test("names its engine and passes nothing recorded", () => {
    const draft = { project: "E:/p", cwd: "E:/p", start: { kind: "resume" as const }, engine: "antigravity" as const };
    const target = targetFor("s", "E:/p", draft, undefined, false, "plan", null, "gemini-4-neon");
    expect(target.engine).toBe("antigravity");
    expect(target.mode).toBeNull();
    expect(target.model).toBeNull();
    expect(targetFor("s", "E:/p", undefined, undefined, false, null, "antigravity").engine).toBe("antigravity");
  });

  test("agyOf reads the picker's value; the default model is the empty id", () => {
    expect(agyOf(agyChoice("gemini-4-neon"))).toBe("gemini-4-neon");
    expect(agyOf(agyChoice(""))).toBe("");
    expect(agyOf("codex:gpt")).toBeNull();
  });
});

describe("7b.38: a past Antigravity session", () => {
  // A notice of agy's (a refused load, say) counts as no rows.
  const notice: Item = {
    id: "agy:n1",
    body: { kind: "notice", text: "Antigravity could not load the session." },
  } as unknown as Item;

  // A past session with no copy opens to no rows (review finding 5).
  async function past(items: Item[] = []) {
    const overview = (await fake.overview()) as Overview;
    const tile = overview.tiles[0]!;
    tile.sessions = [{ id: "agy-1", title: "Earlier", lastPrompt: null, modifiedMs: 0, live: "notLive", engine: "antigravity" }, ...tile.sessions];
    act(() =>
      useHive.setState({
        overview,
        agyInstalled: true,
        agyChoices: LISTS,
        sessions: { "agy-1": { items, more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    render(<Composer session="agy-1" />);
    return tile.path;
  }

  test("shows Load conversation, and the composer's focus starts nothing", async () => {
    await past();
    expect(screen.getByRole("button", { name: "Load conversation" })).toBeDefined();
    await act(async () => {
      fireEvent.focus(screen.getByRole("textbox", { name: "Message" }));
    });
    expect(fake.calls.filter((c) => c.startsWith("warm"))).toEqual([]);
  });

  test("Load conversation starts its agy, resuming it", async () => {
    await past();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Load conversation" }));
    });
    expect(fake.calls).toContain("warm agy-1 resume");
  });

  test("once its conversation is shown, the button goes", async () => {
    const reply = { id: "agy:a1", body: { kind: "reply", text: "Hello", blocks: [] } } as unknown as Item;
    await past([notice, reply]);
    expect(screen.queryByRole("button", { name: "Load conversation" })).toBeNull();
  });

  test("its picker lists agy's models only, with no handoff", async () => {
    await past();
    expect(options("Model")).toEqual(["Antigravity, default model", "Gemini 4 Neon", "Gemini 4 Hydrogen"]);
  });

  // Refused in 7b.38; since 7b.39 (agy 1.5.23's session/fork) a fork is a draft of its own, on
  // Antigravity, copying the session it came from.
  test("its fork is an Antigravity draft copying it", async () => {
    await past();
    act(() => useHive.getState().fork("agy-1"));
    expect(useHive.getState().error).toBeNull();
    const draft = Object.values(useHive.getState().drafts).find((d) => d.start.kind === "fork");
    expect(draft).toMatchObject({ start: { kind: "fork", from: "agy-1" }, engine: "antigravity" });
  });
});

describe("7b.38: an Antigravity conversation is agy's, never moved to the Recycle Bin", () => {
  const DAY = 86_400_000;
  const old = (id: string, engine?: "antigravity") => ({ id, title: id, lastPrompt: null, modifiedMs: Date.now() - 40 * DAY, live: "notLive" as const, ...(engine ? { engine } : {}) });

  test("Clean up lists none", () => {
    act(() => useHive.setState({ cleanup: { project: "E:/p", session: null } }));
    render(<CleanupDialog project="E:/p" sessions={[old("c1"), old("g1", "antigravity")]} />);
    const list = screen.getByRole("list", { name: "Sessions" });
    expect(list.textContent).toContain("c1");
    expect(list.textContent).not.toContain("g1");
  });

  test("its tab's menu offers no Recycle Bin move; a Claude tab's still does", () => {
    render(<Tabs project="E:/p" sessions={[old("g1", "antigravity"), old("c1")]} current="g1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    expect(screen.queryByRole("menuitem", { name: /Recycle Bin/ })).toBeNull();
    fireEvent.keyDown(document, { key: "Escape" });
    cleanup();
    render(<Tabs project="E:/p" sessions={[old("c1")]} current="c1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /c1/ }));
    expect(screen.getByRole("menuitem", { name: /Recycle Bin/ })).toBeDefined();
  });
});

describe("7b.38: images Antigravity made for the session (the spec's amendment of 2026-12-03)", () => {
  const SESSION = "364ae806-2bb7-49d5-9028-5a5aedc3f293";
  const BRAIN = `C:/Users/u/.gemini/antigravity-cli/brain/${SESSION}`;

  test("a reply's text names them by file name, in its own session's folder only, each once", () => {
    const text = [
      `[dog_1.jpg](/${BRAIN}/dog_1.jpg)`,
      `again ${BRAIN.replaceAll("/", "\\")}\\dog_1.jpg`,
      `and ${BRAIN}/Cat.PNG`,
      `not ${BRAIN}/notes.md`,
      "nor C:/Users/u/.gemini/antigravity-cli/brain/other-session/x.png",
    ].join("\n");
    expect(agyImageNames(SESSION, text)).toEqual(["dog_1.jpg", "Cat.PNG"]);
  });

  function reply(id: string, text: string): Item {
    return { id, body: { kind: "reply", model: null, blocks: [{ kind: "text", text }] } } as unknown as Item;
  }

  test("shown under an Antigravity reply, and larger on a click", async () => {
    fake.agyImages[`${SESSION}/dog_1.jpg`] = "data:image/jpeg;base64,AAAA";
    render(<ItemRow session={SESSION} item={reply("agy:r1", `Here it is: [dog_1.jpg](/${BRAIN}/dog_1.jpg)`)} root={null} />);
    const image = await screen.findByRole("img", { name: "dog_1.jpg" });
    expect(image.getAttribute("src")).toBe("data:image/jpeg;base64,AAAA");
    expect(fake.calls).toContain(`agyImage ${SESSION} dog_1.jpg`);
    fireEvent.click(screen.getByRole("button", { name: "Show dog_1.jpg larger" }));
    expect(screen.getByRole("button", { name: "Show dog_1.jpg smaller" })).toBeDefined();
  });

  test("one core refuses says why, in place of the image", async () => {
    render(<ItemRow session={SESSION} item={reply("agy:r1", `${BRAIN}/gone.png`)} root={null} />);
    expect(await screen.findByText(/gone.png could not be shown/)).toBeDefined();
  });

  test("a Claude reply naming such a path shows none", () => {
    render(<ItemRow session={SESSION} item={reply("reply:r1", `${BRAIN}/dog_1.jpg`)} root={null} />);
    expect(screen.queryByRole("img")).toBeNull();
    expect(fake.calls.filter((c) => c.startsWith("agyImage"))).toEqual([]);
  });
});
