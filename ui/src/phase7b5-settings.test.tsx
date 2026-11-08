// Phase 7b.5, item 32 (enhancement settings-page): a settings page from the top bar, over the
// view, with the conversation's font and size (bundled faces and the machine's installed ones,
// decided 2026-10-27), its background (the conversation only), and the folder Add project opens
// in; each choice shows at once and is kept; Esc closes the page before anything else it covers.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { contrast, READ_GROUND, REPLY_TEXT } from "./chat/look";
import { GROUNDS } from "./chrome/Settings";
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

const page = () => screen.queryByRole("dialog", { name: "Settings" });
const fontSelect = () => within(page()!).getByRole("combobox", { name: "Font" }) as HTMLSelectElement;
const sizeSelect = () => within(page()!).getByRole("combobox", { name: "Text size" }) as HTMLSelectElement;
const conversation = () => screen.getByRole("region", { name: "Conversation" });

async function openSettings() {
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await waitFor(() => expect(page()).not.toBeNull());
  return page()!;
}

/** atlas's latest session showing, then the settings page over it. */
async function inSession() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(conversation()).not.toBeNull());
  return openSettings();
}

describe("the settings page", () => {
  test("opens from the top bar over the view, and Esc puts the view back as it was", async () => {
    await inSession();
    const view = useHive.getState().view;
    fireEvent.keyDown(window, { key: "Escape" });
    expect(page()).toBeNull();
    expect(useHive.getState().view).toEqual(view); // Esc did not also leave the session
  });

  test("Close closes it", async () => {
    render(<App />);
    await findTile("atlas");
    await openSettings();
    fireEvent.click(within(page()!).getByRole("button", { name: "Close" }));
    expect(page()).toBeNull();
  });

  test("offers Hive's own font, the bundled faces and the installed ones, read once a run", async () => {
    await inSession();
    await waitFor(() => expect(within(fontSelect()).queryByRole("option", { name: "Segoe UI" })).not.toBeNull());
    const groups = [...fontSelect().querySelectorAll("optgroup")].map((g) => g.label);
    expect(groups).toEqual(["Bundled with Hive", "Installed on this computer"]);
    expect(fontSelect().options[0]!.textContent).toBe("Hive's own (Atkinson Hyperlegible)");
    expect(within(fontSelect()).getByRole("option", { name: "IBM Plex Sans" })).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    await openSettings();
    expect(fake.calls.filter((c) => c === "installedFonts")).toHaveLength(1);
  });

  test("a font and a size change the conversation at once and are kept", async () => {
    await inSession();
    await waitFor(() => expect(within(fontSelect()).queryByRole("option", { name: "Segoe UI" })).not.toBeNull());
    fireEvent.change(fontSelect(), { target: { value: "Segoe UI" } });
    fireEvent.change(sizeSelect(), { target: { value: "18" } });
    await waitFor(() => expect(fake.settingsState.chatFontSize).toBe(18));
    expect(fake.settingsState.chatFont).toBe("Segoe UI");
    expect(conversation().style.getPropertyValue("--font-read")).toBe('"Segoe UI", "Atkinson Hyperlegible", system-ui, sans-serif');
    expect(conversation().style.getPropertyValue("--chat-size")).toBe("18px");
    // Back to Hive's own: the properties go.
    fireEvent.change(fontSelect(), { target: { value: "" } });
    fireEvent.change(sizeSelect(), { target: { value: "" } });
    await waitFor(() => expect(fake.settingsState.chatFontSize).toBeNull());
    expect(fake.settingsState.chatFont).toBeNull();
    expect(conversation().style.getPropertyValue("--font-read")).toBe("");
    expect(conversation().style.getPropertyValue("--chat-size")).toBe("");
  });

  test("a background changes the conversation alone; Hive's own puts it back", async () => {
    await inSession();
    fireEvent.click(within(page()!).getByRole("radio", { name: "Night blue" }));
    await waitFor(() => expect(fake.settingsState.chatGround).toBe("#0c1626"));
    expect(conversation().style.getPropertyValue("--chat-ground")).toBe("#0c1626");
    expect(within(page()!).getByRole("radio", { name: "Night blue" }).getAttribute("aria-checked")).toBe("true");
    // The rail is not the conversation: it carries no ground of its own.
    expect(screen.getByRole("navigation", { name: "Projects" }).style.getPropertyValue("--chat-ground")).toBe("");
    fireEvent.click(within(page()!).getByRole("radio", { name: "Hive" }));
    await waitFor(() => expect(fake.settingsState.chatGround).toBeNull());
    expect(conversation().style.getPropertyValue("--chat-ground")).toBe("");
  });

  test("a colour of the user's own is kept, and a light one is warned about", async () => {
    await inSession();
    const own = within(page()!).getByLabelText("A colour of your own");
    fireEvent.change(own, { target: { value: "#203040" } });
    await waitFor(() => expect(fake.settingsState.chatGround).toBe("#203040"));
    expect(within(page()!).queryByText("Text may be hard to read on this background.")).toBeNull();
    fireEvent.change(own, { target: { value: "#e0e0e0" } });
    await waitFor(() => expect(fake.settingsState.chatGround).toBe("#e0e0e0"));
    expect(within(page()!).getByText("Text may be hard to read on this background.")).not.toBeNull();
  });

  test("a kept font no longer installed still shows as chosen", async () => {
    fake.settingsState = { ...fake.settingsState, chatFont: "Gone Sans" };
    await inSession();
    await waitFor(() => expect(within(fontSelect()).queryByRole("option", { name: "Gone Sans (not installed)" })).not.toBeNull());
    expect(fontSelect().value).toBe("Gone Sans");
  });

  test("kept from the last run, the font and background show on the conversation", async () => {
    fake.settingsState = { ...fake.settingsState, chatFont: "Arial", chatFontSize: 13, chatGround: "#171717" };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(conversation().style.getPropertyValue("--chat-ground")).toBe("#171717"));
    expect(conversation().style.getPropertyValue("--chat-size")).toBe("13px");
  });

  test("Add project's folder is chosen with the picker, shown, and reset", async () => {
    render(<App />);
    await findTile("atlas");
    useHive.setState({ settingsSection: "projects" });
    const p = await openSettings();
    expect(within(p).getByText("Wherever Windows opens it")).not.toBeNull();
    fake.live.folder = "E:\\Development";
    fireEvent.click(within(p).getByRole("button", { name: "Choose…" }));
    await waitFor(() => expect(fake.settingsState.projectFolder).toBe("E:\\Development"));
    expect(fake.calls).toContain("pickFolder default");
    expect(within(p).getByText("E:\\Development")).not.toBeNull();
    fireEvent.click(within(p).getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(fake.settingsState.projectFolder).toBeNull());
    expect(within(p).getByText("Wherever Windows opens it")).not.toBeNull();
  });

  test("a picker cancelled keeps the folder", async () => {
    fake.settingsState = { ...fake.settingsState, projectFolder: "E:\\kept" };
    render(<App />);
    await findTile("atlas");
    useHive.setState({ settingsSection: "projects" });
    const p = await openSettings();
    fake.live.folder = null;
    fireEvent.click(within(p).getByRole("button", { name: "Choose…" }));
    await waitFor(() => expect(fake.calls).toContain("pickFolder default"));
    await act(async () => {});
    expect(fake.calls.filter((c) => c.startsWith("setProjectFolder"))).toEqual([]);
    expect(within(p).getByText("E:\\kept")).not.toBeNull();
  });

  test("a choice the shell cannot keep says why", async () => {
    render(<App />);
    await findTile("atlas");
    await openSettings();
    fake.setChatGround = async () => {
      throw "the background holds until Hive closes, but was not saved: denied";
    };
    fireEvent.click(within(page()!).getByRole("radio", { name: "Slate" }));
    await waitFor(() => expect(useHive.getState().error).toContain("was not saved"));
  });
});

describe("the grounds offered", () => {
  test("each keeps reply text readable, and the first is Hive's own", () => {
    expect(GROUNDS[0]!.colour).toBe(READ_GROUND);
    for (const g of GROUNDS) expect(contrast(REPLY_TEXT, g.colour)).toBeGreaterThanOrEqual(4.5);
  });

  test("contrast is the WCAG ratio", () => {
    expect(contrast("#ffffff", "#000000")).toBeCloseTo(21, 5);
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrast("#777777", "#777777")).toBe(1);
  });
});
