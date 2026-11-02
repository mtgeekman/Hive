// Phase 7b.4, Remote Control (enhancement remote-control): a switch in the right panel on the
// session's running process, offered only while Hive runs it; turned on, it says where it stands
// as the CLI does and gives the session's link, which opens in the browser; turned off, it goes.
// The close dialog says a remote session would end.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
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

/** Opens atlas's newest session; `live` starts its process first. */
async function open(live: boolean) {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  if (live) {
    act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live["atlas-s0"]?.process.kind).toBe("live"));
  }
  return screen.getByRole("complementary", { name: "This session" });
}

const toggle = (panel: HTMLElement) => within(panel).getByRole("switch", { name: "Remote Control" });
const words = (panel: HTMLElement) => panel.querySelector(".remote-state")?.textContent;
const asked = () => fake.calls.filter((c) => c.startsWith("setRemoteControl"));

describe("Remote Control", () => {
  test("is not offered until the session's process runs in Hive", async () => {
    const panel = await open(false);
    expect(toggle(panel)).toHaveProperty("disabled", true);
    expect(toggle(panel).getAttribute("aria-checked")).toBe("false");
    expect(words(panel)).toBe("Off · needs the session running in Hive");
  });

  test("turned on, it says where it stands and gives the link, which opens in the browser", async () => {
    const panel = await open(true);
    expect(words(panel)).toBe("Off");
    fireEvent.click(toggle(panel));
    // Listed on claude.ai by its project and its name.
    await waitFor(() => expect(asked()).toEqual(["setRemoteControl atlas-s0 true atlas: atlas session 1"]));
    // As p35: ready, the link, then connected to claude.ai (well before any device opens it).
    await waitFor(() => expect(words(panel)).toBe("On · open the link on another device"));
    expect(toggle(panel).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(within(panel).getByRole("button", { name: "Open link" }));
    expect(fake.calls).toContain("openLink https://remote-control.localhost/session");
  });

  test("ready is still connecting; connected is the link to open, never a device arrived", async () => {
    const panel = await open(true);
    const state = useHive.getState().live["atlas-s0"]!;
    const url = "https://remote-control.localhost/session";
    act(() => fake.live.emitState({ ...state, remote: { state: "ready", url }, revision: state.revision + 1 }));
    await waitFor(() => expect(words(panel)).toBe("Connecting to claude.ai…"));
    act(() => fake.live.emitState({ ...state, remote: { state: "connected", url }, revision: state.revision + 2 }));
    await waitFor(() => expect(words(panel)).toBe("On · open the link on another device"));
  });

  test("shows as turning on until the CLI says more", async () => {
    const panel = await open(true);
    const state = useHive.getState().live["atlas-s0"]!;
    act(() => fake.live.emitState({ ...state, remote: { state: "starting", url: null }, revision: state.revision + 1 }));
    await waitFor(() => expect(words(panel)).toBe("Turning on…"));
    expect(within(panel).queryByRole("button", { name: "Open link" })).toBeNull();
  });

  test("turned off, it goes", async () => {
    const panel = await open(true);
    fireEvent.click(toggle(panel));
    await waitFor(() => expect(toggle(panel).getAttribute("aria-checked")).toBe("true"));
    fireEvent.click(toggle(panel));
    await waitFor(() => expect(toggle(panel).getAttribute("aria-checked")).toBe("false"));
    expect(asked().at(-1)).toBe("setRemoteControl atlas-s0 false -");
    expect(within(panel).queryByRole("button", { name: "Open link" })).toBeNull();
    expect(words(panel)).toBe("Off");
  });

  test("a refusal says why, and it stays off", async () => {
    fake.setRemoteControl = async () => {
      throw "Remote Control needs a claude.ai subscription";
    };
    const panel = await open(true);
    fireEvent.click(toggle(panel));
    await waitFor(() => expect(useHive.getState().error).toBe("Remote Control needs a claude.ai subscription"));
    expect(toggle(panel).getAttribute("aria-checked")).toBe("false");
  });
});

describe("the close dialog", () => {
  test("says a remote session would end", async () => {
    await open(false);
    act(() => fake.live.askClose({ sessions: false, remote: true, terminals: [], unsaved: false }));
    expect((await screen.findByRole("alertdialog")).textContent).toContain("Remote Control is on for a session. Closing Hive ends its remote session.");
    fireEvent.keyDown(window, { key: "Escape" });
    act(() => fake.live.askClose({ sessions: true, remote: true, terminals: [], unsaved: false }));
    const text = (await screen.findByRole("alertdialog")).textContent;
    expect(text).toContain("Closing Hive stops every session it runs.");
    expect(text).toContain("its remote session ends too");
  });
});
