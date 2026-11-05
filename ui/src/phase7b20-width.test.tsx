// Phase 7b.20 item 189: a slider in Settings sets how wide the conversation runs, from its column
// up to the pane's full width, for every session.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import chatCss from "./chat/chat.css?raw";
import { chatLook } from "./chat/look";
import { SettingsPage, widthWords } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { Settings } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings }));
});

afterEach(() => cleanup());

const withWidth = (chatWidth: number | null) => ({ ...useHive.getState().settings!, chatWidth }) as Settings;

describe("item 189: the conversation's width", () => {
  test("is the column until set, and the stylesheet widens the column by the share set", () => {
    expect(chatLook(withWidth(null))).not.toHaveProperty("--chat-width");
    expect(chatLook(withWidth(500))).toHaveProperty("--chat-width", "0.5");
    expect(chatLook(withWidth(1000))).toHaveProperty("--chat-width", "1");
    const at = chatCss.indexOf(".chat-line > * {");
    const rule = chatCss.slice(at, chatCss.indexOf("}", at));
    expect(rule).toContain("max-width: calc(752px + (100% - 752px) * var(--chat-width, 0))");
  });

  test("says in words where it stands", () => {
    expect(widthWords(0)).toBe("Its column");
    expect(widthWords(1000)).toBe("Full width");
    expect(widthWords(350)).toBe("35% of the way to full width");
  });

  test("the slider keeps what it is moved to, and its left end is the column again", async () => {
    render(<SettingsPage />);
    const slider = screen.getByRole("slider", { name: /Width/ }) as HTMLInputElement;
    expect(slider.value).toBe("0");
    expect(slider.getAttribute("aria-valuetext")).toBe("Its column");
    fireEvent.change(slider, { target: { value: "650" } });
    await waitFor(() => expect(fake.calls).toContain("setChatWidth 650"));
    expect(useHive.getState().settings?.chatWidth).toBe(650);
    expect(screen.getByText("65% of the way to full width")).toBeDefined();
    fireEvent.change(slider, { target: { value: "0" } });
    await waitFor(() => expect(fake.calls).toContain("setChatWidth null"));
    expect(useHive.getState().settings?.chatWidth).toBeNull();
  });
});
