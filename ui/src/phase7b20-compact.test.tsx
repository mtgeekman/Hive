// Phase 7b.20 item 192: past a context size set in Settings, Hive suggests Compact on a session:
// the Context row's Compact stands out and the session's tab is marked. Off by default; a
// suggestion only.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import chatCss from "./chat/chat.css?raw";
import { compactMark, compactSuggested } from "./chat/compact";
import { ContextFact } from "./chat/Context";
import { Tabs } from "./chat/Tabs";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { COMPACT_AT_DEFAULT, type SessionFacts, type SessionSummary } from "./generated/core";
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

const markAt = (compactAt: number | null) => act(() => useHive.setState({ settings: { ...useHive.getState().settings!, compactAt } }));
const factsWith = (context: number | null) => ({ context }) as SessionFacts;

describe("item 192: when compacting is suggested", () => {
  test("only past a mark that is set, the mark itself included", () => {
    expect(compactSuggested(900_000, null)).toBe(false);
    expect(compactSuggested(null, 400_000)).toBe(false);
    expect(compactSuggested(399_999, 400_000)).toBe(false);
    expect(compactSuggested(400_000, 400_000)).toBe(true);
    expect(compactMark(400_000)).toBe("400k");
    expect(compactMark(1_000_000)).toBe("1M");
    expect(compactMark(1_050_000)).toBe("1050k");
  });
});

describe("item 192: the Context row", () => {
  test("Compact stands out past the mark, and not while the mark is off", () => {
    const view = render(
      <dl>
        <ContextFact session="s" total={450_000} live={undefined} />
      </dl>,
    );
    const compact = () => screen.getByRole("button", { name: "Compact" });
    expect(compact().classList.contains("suggested")).toBe(false);
    markAt(400_000);
    expect(compact().classList.contains("suggested")).toBe(true);
    view.rerender(
      <dl>
        <ContextFact session="s" total={120_000} live={undefined} />
      </dl>,
    );
    // Compacted: the newest reply's context is under the mark, and the suggestion goes.
    expect(compact().classList.contains("suggested")).toBe(false);
    expect(chatCss).toContain(".context-compact.suggested {");
  });
});

describe("item 192: the session's tab", () => {
  const summary = (id: string): SessionSummary =>
    ({ id, project: "E:\\p", title: id, firstPrompt: id, modifiedMs: Date.now(), messages: 2, live: false }) as unknown as SessionSummary;

  test("a session past the mark is marked, one under it and one not read are not", () => {
    markAt(400_000);
    act(() => useHive.setState({ facts: { big: factsWith(510_000), small: factsWith(90_000) } }));
    render(<Tabs project="E:\p" sessions={[summary("big"), summary("small"), summary("unread")]} current="small" root={null} />);
    const tab = (id: string) => document.querySelector(`[data-session="${id}"]`) as HTMLElement;
    expect(within(tab("big")).getByLabelText("Compacting suggested")).toBeDefined();
    expect(within(tab("small")).queryByLabelText("Compacting suggested")).toBeNull();
    expect(within(tab("unread")).queryByLabelText("Compacting suggested")).toBeNull();
    markAt(null);
    expect(within(tab("big")).queryByLabelText("Compacting suggested")).toBeNull();
  });
});

describe("7b.20 review finding 6: a mark between the select's steps", () => {
  test("is offered as it is, not shown as another", () => {
    markAt(420_000);
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const marks = screen.getByRole("combobox", { name: "Past how many tokens" }) as HTMLSelectElement;
    expect(marks.value).toBe("420000");
    expect(marks.selectedOptions[0]!.textContent).toBe("past 420k tokens");
    // The steps are all still there.
    expect(within(marks).getByRole("option", { name: "past 400k tokens" })).toBeDefined();
  });
});

describe("item 192: Settings", () => {
  test("off by default; turned on it starts at 400k, and the mark can move", async () => {
    useHive.setState({ settingsSection: "sessions" });
    render(<SettingsPage />);
    const box = screen.getByRole("checkbox", { name: /Suggest compacting/ }) as HTMLInputElement;
    const marks = screen.getByRole("combobox", { name: "Past how many tokens" }) as HTMLSelectElement;
    expect(box.checked).toBe(false);
    expect(marks.disabled).toBe(true);
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls).toContain(`setCompactAt ${COMPACT_AT_DEFAULT}`));
    expect(COMPACT_AT_DEFAULT).toBe(400_000);
    expect(marks.disabled).toBe(false);
    fireEvent.change(marks, { target: { value: "500000" } });
    await waitFor(() => expect(fake.calls).toContain("setCompactAt 500000"));
    fireEvent.click(box);
    await waitFor(() => expect(fake.calls).toContain("setCompactAt null"));
    expect(useHive.getState().settings?.compactAt).toBeNull();
  });
});
