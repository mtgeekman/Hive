// Phase 7b.16's review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { FilePane } from "./chat/FilePane";
import { ClaudeMdDialog, ClaudeMdPane, forgetAway } from "./chrome/ClaudeMd";
import { InstructionsButton } from "./chrome/Instructions";
import { NotesButtons } from "./chrome/Notes";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { ProjectSpends } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";

const PROJECT = "E:\\p";
let fake: Fake;

afterEach(() => {
  cleanup();
  forgetAway();
});

beforeEach(() => {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  act(() =>
    useHive.setState({
      settingsOpen: false,
      claudeMdOpen: null,
      claudeMdDirty: false,
      claudeMdLeaving: false,
      claudeMdEdits: [],
      overview: { chat: { folder: "", folders: [] }, tiles: [{ key: PROJECT, name: "p", path: "E:\\p" }] } as never,
    }),
  );
});

describe("finding 1: the file list's divider drags", () => {
  test("a drag up makes the pane taller and keeps it", async () => {
    render(<FilePane session="s" project={PROJECT} root="E:\p" open />);
    const grip = screen.getByRole("separator", { name: "Resize the file list" });
    const was = Number(grip.getAttribute("aria-valuenow"));
    fireEvent.pointerDown(grip, { button: 0, buttons: 1, pointerId: 1, clientY: 500 });
    fireEvent.pointerMove(grip, { button: 0, buttons: 1, pointerId: 1, clientY: 440 });
    expect(grip.getAttribute("aria-valuenow")).toBe(String(was + 60));
    fireEvent.pointerUp(grip, { button: 0, pointerId: 1, clientY: 440 });
    await waitFor(() => expect(fake.calls).toContain(`setFilePaneHeight ${was + 60}`));
  });

  test("the handlers reach the element, not an attribute named after them", () => {
    render(<FilePane session="s" project={PROJECT} root="E:\p" open />);
    expect(screen.getByRole("separator", { name: "Resize the file list" }).hasAttribute("handlers")).toBe(false);
  });
});

describe("finding 2: leaving the editor keeps what was typed", () => {
  const openAndType = async () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    const view = render(<ClaudeMdPane project={PROJECT} name="p" />);
    await screen.findByRole("heading", { name: "The project" });
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.change(await screen.findByRole("textbox"), { target: { value: "unsaved" } });
    return view;
  };

  test("gone to another project and back, the text and its Undo are still there", async () => {
    const view = await openAndType();
    view.unmount();
    render(<ClaudeMdPane project={PROJECT} name="p" />);
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    expect(box.value).toBe("unsaved");
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(box.value).toBe("# The project\n");
  });

  test("while it is away core still holds the draft, for a session and for the quit check", async () => {
    const view = await openAndType();
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("claudeMdEditor") && c.includes("unsaved"))).toBe(true));
    view.unmount();
    expect(fake.calls.filter((c) => c.startsWith("claudeMdEditor")).at(-1)).not.toContain(" null");
  });

  test("the button says a project's file has unsaved text", async () => {
    const view = await openAndType();
    view.unmount();
    // Since 7b.21 item 206 one button opens the CLAUDE.md, skills and agents tabs.
    render(<InstructionsButton project={PROJECT} />);
    expect(screen.getByRole("button", { name: "Agent Instructions *" })).toBeTruthy();
  });

  test("Discard forgets it, and tells core so", async () => {
    await openAndType();
    await waitFor(() => expect(useHive.getState().claudeMdDirty).toBe(true));
    fireEvent.click(screen.getByRole("button", { name: /^Close/ }));
    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    cleanup();
    expect(fake.calls.filter((c) => c.startsWith("claudeMdEditor")).at(-1)).toBe(`claudeMdEditor ${PROJECT} null`);
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    render(<ClaudeMdPane project={PROJECT} name="p" />);
    expect(await screen.findByRole("heading", { name: "The project" })).toBeTruthy();
  });
});

describe("finding 3: the editor belongs to its project's view", () => {
  test("going to another project closes it, so that project's preview shows", async () => {
    let stop = () => undefined as void;
    await act(async () => {
      stop = useHive.getState().start();
      await Promise.resolve();
    });
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" }, claudeMdOpen: PROJECT }));
    act(() => useHive.setState({ view: { kind: "session", project: "E:\\other", session: "t" } }));
    expect(useHive.getState().claudeMdOpen).toBeNull();
    expect(previewCovered(useHive.getState())).toBe(false);
    stop();
  });
});

describe("finding 8: clearing the goal's box keeps what it notifies", () => {
  test("clear, then type a new goal: notify and how close are as they were", async () => {
    act(() =>
      useHive.setState({
        settingsOpen: true,
        settings: { ...useHive.getState().settings!, usageGoal: { perDay: 14, notify: true, within: 10 } },
      }),
    );
    useHive.setState({ settingsSection: "usage" });
    render(<SettingsPage />);
    const box = screen.getByRole("spinbutton", { name: /Daily goal/ });
    fireEvent.change(box, { target: { value: "" } });
    expect(useHive.getState().settings?.usageGoal).toBeNull();
    fireEvent.change(box, { target: { value: "20" } });
    expect(useHive.getState().settings?.usageGoal).toEqual({ perDay: 20, notify: true, within: 10 });
  });
});

describe("finding 10: a Save's answer takes nothing typed since", () => {
  test("text typed while the save was on its way stays, and the file reads as unsaved", async () => {
    let release: () => void = () => undefined;
    const answered = new Promise<void>((resolve) => {
      release = resolve;
    });
    const save = fake.claudeMdSave;
    fake.claudeMdSave = async (...args) => {
      const done = await save(...args);
      await answered;
      return done;
    };
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    render(<ClaudeMdPane project={PROJECT} name="p" />);
    await screen.findByRole("heading", { name: "The project" });
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "sent" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    fireEvent.change(box, { target: { value: "sent and more" } });
    await act(async () => release());
    await waitFor(() => expect(fake.claudeMd.project.text).toBe("sent"));
    expect(box.value).toBe("sent and more");
    expect(screen.queryByText("Saved")).toBeNull();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(false);
  });
});

describe("re-review 1: the pane and the dialog hand over in one commit", () => {
  test("from a session to Focus on the same project, the text and its Undo stay, and core keeps them", async () => {
    act(() => useHive.setState({ claudeMdOpen: PROJECT }));
    const view = render(<ClaudeMdPane project={PROJECT} name="p" />);
    await screen.findByRole("heading", { name: "The project" });
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.change(await screen.findByRole("textbox"), { target: { value: "unsaved" } });
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("claudeMdEditor") && c.includes("unsaved"))).toBe(true));
    view.rerender(<ClaudeMdDialog project={PROJECT} name="p" />);
    const box = (await screen.findByRole("textbox")) as HTMLTextAreaElement;
    expect(box.value).toBe("unsaved");
    await waitFor(() => expect(useHive.getState().claudeMdDirty).toBe(true));
    const told = fake.calls.filter((c) => c.startsWith("claudeMdEditor"));
    expect(told.at(-1)).toContain("unsaved");
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(box.value).toBe("# The project\n");
  });
});

describe("re-review 4: the dollars belong to the project they are for", () => {
  test("a switch of project shows nothing of the last one's while the new one is read", async () => {
    fake.spends[PROJECT] = { spend: { micros: 5_000_000, models: [], counted: 1, leftOut: 0 }, sessions: [] };
    act(() => useHive.setState({ notes: {} }));
    const view = render(<NotesButtons project={PROJECT} />);
    expect(await screen.findByRole("button", { name: "$5.00" })).toBeTruthy();
    let answer: (spends: ProjectSpends) => void = () => undefined;
    fake.projectSpend = () =>
      new Promise((resolve) => {
        answer = resolve;
      });
    view.rerender(<NotesButtons project="E:\\other" />);
    expect(screen.queryByRole("button", { name: "$5.00" })).toBeNull();
    await act(async () => answer({ spend: { micros: 7_000_000, models: [], counted: 1, leftOut: 0 }, sessions: [] }));
    expect(screen.getByRole("button", { name: "$7.00" })).toBeTruthy();
  });
});

describe("re-review 6: a change accepted after the user left its project", () => {
  test("opens no editor out of view, says so on the button, and waits for the project", async () => {
    act(() => useHive.setState({ view: { kind: "session", project: "E:\\other", session: "t" }, claudeMdHeld: {} }));
    let stop = () => undefined as void;
    await act(async () => {
      stop = useHive.getState().start();
      await Promise.resolve();
    });
    act(() => fake.emitClaudeMdEdit({ project: PROJECT, file: "project", text: "# New" }));
    const state = useHive.getState();
    expect(state.claudeMdOpen).toBeNull();
    expect(previewCovered(state)).toBe(false);
    expect(state.claudeMdHeld[PROJECT]).toBe(true);
    expect(state.claudeMdEdits[0]?.text).toBe("# New");
    act(() => useHive.setState({ claudeMdEdits: [], claudeMdHeld: {} }));
    stop();
  });

  test("in view, it opens the editor as before", async () => {
    act(() => useHive.setState({ view: { kind: "session", project: PROJECT, session: "s" } }));
    let stop = () => undefined as void;
    await act(async () => {
      stop = useHive.getState().start();
      await Promise.resolve();
    });
    act(() => fake.emitClaudeMdEdit({ project: PROJECT, file: "project", text: "# New" }));
    expect(useHive.getState().claudeMdOpen).toBe(PROJECT);
    act(() => useHive.setState({ claudeMdOpen: null, claudeMdEdits: [], claudeMdHeld: {} }));
    stop();
  });
});
