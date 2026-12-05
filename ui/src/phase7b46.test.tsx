// Phase 7b.46, the user's items.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { CompactBanner } from "./chat/CompactBanner";
import { SettingsPage } from "./chrome/Settings";
import { createFake } from "./fake";
import { PREVIEW_QUESTIONS } from "./fake-live";
import type { HomeInfo, LiveState, Question, SessionFacts } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** Opens cinder's newest session with a card asking `questions`. */
async function questionCard(questions: Question[]) {
  const fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  act(() => void fake.live.askQuestions("cinder-s0", questions));
  return screen.findByRole("region", { name: "Claude asks you" });
}

describe("the compact banner's Compact is one click (t582)", () => {
  // 2026-12-04, the user: after Compact, the banner offered Compact again. The turn of /compact
  // disables it only while it runs; after it, until the session's context is read again, the
  // session is still past the mark. Compact now hides the banner as Dismiss does: it shows again
  // once the session has been under the mark and is past it again.
  test("Compact hides the banner until the session is past the mark again", async () => {
    const fake = createFake({ now: Date.now() });
    setIpc(fake);
    const settings = await fake.settings();
    const context = (tokens: number) => act(() => useHive.setState({ facts: { s: { context: tokens } as SessionFacts } }));
    const banner = () => screen.queryByRole("status", { name: "Compacting suggested" });
    act(() =>
      useHive.setState({
        settings: { ...settings, compactAt: 400_000, compactBanner: true },
        live: { s: { process: { kind: "live" }, turn: { kind: "idle" } } as unknown as LiveState },
        send: (async () => true) as never,
      }),
    );
    context(450_000);
    render(<CompactBanner session="s" />);
    fireEvent.click(screen.getByRole("button", { name: "Compact" }));
    expect(banner()).toBeNull();
    context(450_000);
    expect(banner()).toBeNull();
    context(60_000);
    context(420_000);
    expect(banner()).not.toBeNull();
  });
});

describe("7b.46 review finding 3: a Compact that does not compact", () => {
  // The banner hid on Compact until the session was under the mark; a /compact stopped or failed
  // never got it there, so the banner never came back. It hides now until the context changes:
  // a compaction changes it, and so does the next turn when there was none.
  test("Compact stopped: the banner shows again once the context moves", async () => {
    const fake = createFake({ now: Date.now() });
    setIpc(fake);
    const settings = await fake.settings();
    const context = (tokens: number) => act(() => useHive.setState({ facts: { s: { context: tokens } as SessionFacts } }));
    const banner = () => screen.queryByRole("status", { name: "Compacting suggested" });
    act(() =>
      useHive.setState({
        settings: { ...settings, compactAt: 400_000, compactBanner: true },
        live: { s: { process: { kind: "live" }, turn: { kind: "idle" } } as unknown as LiveState },
        send: (async () => true) as never,
      }),
    );
    context(450_000);
    render(<CompactBanner session="s" />);
    fireEvent.click(screen.getByRole("button", { name: "Compact" }));
    expect(banner()).toBeNull();
    // Stopped: read again at the same size, still hidden (t582's double click).
    context(450_000);
    expect(banner()).toBeNull();
    // The next turn grows it: the compaction did not happen, so the banner is back.
    context(455_000);
    expect(banner()).not.toBeNull();
  });

  test("Dismiss still holds until the session is under the mark", () => {
    const context = (tokens: number) => act(() => useHive.setState({ facts: { s: { context: tokens } as SessionFacts } }));
    act(() => useHive.setState({ settings: { compactAt: 400_000, compactBanner: true } as never }));
    context(450_000);
    render(<CompactBanner session="s" />);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    context(470_000);
    expect(screen.queryByRole("status", { name: "Compacting suggested" })).toBeNull();
  });
});

describe("the Tasks pane's switch for making a phase active (t613)", () => {
  // 2026-12-04, the user: a switch in the Tasks pane, per project and off by default, letting the
  // project's sessions make a phase active with no card.
  test("off by default, and a click turns it on for this project", async () => {
    const fake = createFake({ now: Date.now() });
    setIpc(fake);
    fake.settingsState = { ...fake.settingsState, taskLists: true };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await screen.findByRole("region", { name: "Conversation" });
    fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
    const pane = await screen.findByRole("complementary", { name: "Tasks" });
    const box = await within(pane).findByRole("checkbox", { name: /make a phase active without asking/ });
    await waitFor(() => expect((box as HTMLInputElement).disabled).toBe(false));
    expect((box as HTMLInputElement).checked).toBe(false);
    fireEvent.click(box);
    const project = (useHive.getState().view as { project: string }).project;
    expect(fake.calls).toContain(`changeTasks ${project} sessionsActivate`);
    await waitFor(() => expect((box as HTMLInputElement).checked).toBe(true));
    expect(useHive.getState().tasks[project]?.sessionsActivate).toBe(true);
  });
});

describe("Settings › About: Hive's files and Make portable (t615)", () => {
  // 2026-12-05, the user: portable by default, AppData kept for those on it, and Make portable in
  // Settings for them; nothing moves unless clicked.
  async function about(home: HomeInfo | null, refused: string | null = null) {
    const fake = createFake({ now: Date.now() });
    fake.home = home;
    fake.portableRefused = refused;
    setIpc(fake);
    act(() => useHive.setState({ settingsSection: "about" }));
    render(<SettingsPage />);
    return fake;
  }

  test("on AppData: the folder, and Make portable", async () => {
    const fake = await about({ kind: "appData", data: "C:/Users/you/AppData/Roaming/Hive", portable: "D:/Tools/HiveData" });
    expect(await screen.findByText("C:/Users/you/AppData/Roaming/Hive")).toBeDefined();
    expect(screen.getByText(/in AppData\.$/)).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Make portable" }));
    expect(fake.calls).toContain("makePortable");
    expect((screen.getByRole("button", { name: "Restarting…" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("a refusal says why and leaves the button", async () => {
    await about({ kind: "appData", data: "C:/A/Hive", portable: "D:/T/HiveData" }, "Something is running");
    fireEvent.click(await screen.findByRole("button", { name: "Make portable" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Something is running");
    expect((screen.getByRole("button", { name: "Make portable" }) as HTMLButtonElement).disabled).toBe(false);
  });

  test("portable already, or a folder HIVE_DATA names: no Make portable", async () => {
    await about({ kind: "portable", data: "D:/Tools/HiveData", portable: null });
    expect(await screen.findByText(/portable, beside hive-app\.exe\.$/)).toBeDefined();
    expect(screen.queryByRole("button", { name: "Make portable" })).toBeNull();
  });
});

describe("a question card's previews keep one size (t583)", () => {
  // 2026-12-04, the user: with a long preview on one option and a short one on the next, the card
  // changed height as the pointer moved; the chat keeps its bottom, so the options slid under the
  // pointer, which then pointed at another option. Every option's preview is drawn in one cell, the
  // others hidden, so the cell is the tallest's size whichever shows. jsdom has no layout: the test
  // pins the stack (every preview present, in one cell, one shown), the CSS the overlap.
  test("every option's preview is drawn in one cell, and only the one pointed at shows", async () => {
    const card = await questionCard(PREVIEW_QUESTIONS);
    const cell = card.querySelector(".question-previews");
    expect(cell).not.toBeNull();
    const layers = () => [...cell!.querySelectorAll(":scope > .question-preview")];
    const options = PREVIEW_QUESTIONS[0]!.options.length;
    expect(layers()).toHaveLength(options);
    const shown = () => layers().filter((l) => l.getAttribute("aria-hidden") !== "true");
    expect(shown().map((l) => l.getAttribute("aria-label"))).toEqual(["Preview of Grid"]);
    fireEvent.mouseEnter(within(card).getByText("Cards", { selector: ".option-label" }));
    expect(layers()).toHaveLength(options);
    expect(shown().map((l) => l.getAttribute("aria-label"))).toEqual(["Preview of Cards"]);
    // A hidden layer takes no focus: its links and scroll stay out of Tab's way.
    for (const hidden of layers().filter((l) => l.getAttribute("aria-hidden") === "true")) {
      expect(hidden.hasAttribute("inert")).toBe(true);
    }
  });
});
