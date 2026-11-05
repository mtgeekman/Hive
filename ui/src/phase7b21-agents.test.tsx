// Phase 7b.21 item 206: the agents. A session's proposal on an agent, or a new agent, shows on a
// card of its own, the change formatted with its words marked; accepted, it goes to the editor
// unsaved. One Agent Instructions button opens a room of three tabs, CLAUDE.md, Skills and
// Agents, beside a session.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { ProposalRow } from "./chat/LiveRows";
import { forgetAgentsAway, newAgentText } from "./chrome/Agents";
import { forgetAway } from "./chrome/ClaudeMd";
import { forgetSkillsAway } from "./chrome/Skills";
import { createFake, type Fake } from "./fake";
import type { ProposalCard, Proposed } from "./generated/core";
import { setIpc } from "./ipc";
import { projectFolder, useHive } from "./store";
import { findTile } from "./testTiles";

afterEach(() => cleanup());

const card = (change: Proposed): ProposalCard => ({ requestId: "r1", project: "E:/p", change, summary: "Adds a test writer.", sinceMs: 0 });
const projectKey = () => (useHive.getState().view as { project: string }).project;
const projectRoot = () => projectFolder(useHive.getState(), projectKey());

describe("item 206: an agent's card", () => {
  test("a new agent is offered as Add, its text against nothing", () => {
    render(<ProposalRow session="s" card={card({ kind: "agent", file: { scope: "project", name: "test-writer" }, new: true, before: "", after: "Write tests.\n" })} />);
    const shown = screen.getByRole("region", { name: "Add the project agent test-writer?" });
    expect(within(shown).getByText("Adds a test writer.")).toBeDefined();
    expect(within(shown).getByLabelText("The change, formatted")).toBeDefined();
    expect(within(shown).getByText(/Accept puts it in the agents editor, unsaved/)).toBeDefined();
  });

  test("a change to a global agent is offered as Change, its words marked", () => {
    render(
      <ProposalRow
        session="s"
        card={card({ kind: "agent", file: { scope: "global", name: "reviewer" }, new: false, before: "Review the diff closely.\n", after: "Review the whole diff closely.\n" })}
      />,
    );
    const shown = screen.getByRole("region", { name: "Change the global agent reviewer?" });
    expect([...shown.querySelectorAll(".after mark.diff-word")].map((m) => m.textContent)).toEqual(["whole"]);
  });
});

describe("item 206: the Agent Instructions room", () => {
  const initial = useHive.getState();
  let fake: Fake;

  beforeEach(() => {
    useHive.setState(initial, true);
    forgetAway();
    forgetSkillsAway();
    forgetAgentsAway();
    fake = createFake({ now: Date.now() });
    setIpc(fake);
  });

  async function beside() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByRole("region", { name: "Conversation" });
    return screen.getByRole("button", { name: /^Agent Instructions/ });
  }

  async function agentsTab() {
    fireEvent.click(await beside());
    fireEvent.click(await screen.findByRole("tab", { name: "Agents" }));
    return screen.findByRole("region", { name: /^Agents for / });
  }

  async function editReviewer(pane: HTMLElement, text: string) {
    fireEvent.click(await within(pane).findByRole("button", { name: "reviewer" }));
    await within(pane).findByText("Review the diff closely.");
    fireEvent.click(within(pane).getByRole("button", { name: "Edit" }));
    fireEvent.change(within(pane).getByRole("textbox", { name: "The agent reviewer" }), { target: { value: text } });
  }

  test("one button opens the room at CLAUDE.md, its tabs switch, and it reopens the tab last open", async () => {
    const button = await beside();
    fireEvent.click(button);
    expect(await screen.findByRole("region", { name: /^CLAUDE.md for / })).toBeDefined();
    expect(screen.getByRole("tab", { name: "CLAUDE.md" }).getAttribute("aria-selected")).toBe("true");
    fireEvent.click(screen.getByRole("tab", { name: "Skills" }));
    expect(await screen.findByRole("region", { name: /^Skills for / })).toBeDefined();
    fireEvent.click(screen.getByRole("tab", { name: "Agents" }));
    expect(await screen.findByRole("region", { name: /^Agents for / })).toBeDefined();
    expect(screen.queryByRole("region", { name: /^Skills for / })).toBeNull();
    fireEvent.click(button);
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Agents for / })).toBeNull());
    fireEvent.click(button);
    expect(await screen.findByRole("region", { name: /^Agents for / })).toBeDefined();
  });

  test("the Agents tab lists each scope's agents, and Save writes an edited one as read", async () => {
    const pane = await agentsTab();
    expect(within(await within(pane).findByRole("group", { name: "Global" })).getByRole("button", { name: "reviewer" })).toBeDefined();
    expect(within(pane).getByRole("group", { name: "Plugin, read-only" })).toBeDefined();
    await editReviewer(pane, "Review it.\n");
    expect(within(pane).getByRole("button", { name: "reviewer, unsaved" })).toBeDefined();
    fireEvent.click(within(pane).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls).toContain(`agentSave global/reviewer ${projectRoot()} "Review it.\\n" 1`));
    expect(await within(pane).findByText("Saved")).toBeDefined();
  });

  test("a plugin's agent is read-only: no Save and no Diff", async () => {
    const pane = await agentsTab();
    fireEvent.click(await within(pane).findByRole("button", { name: "kit:helper" }));
    await within(pane).findByText("Help.");
    expect(within(pane).getByRole("button", { name: "Text" })).toBeDefined();
    expect(within(pane).queryByRole("button", { name: "Diff" })).toBeNull();
    expect(within(pane).queryByRole("button", { name: "Save" })).toBeNull();
  });

  test("New agent checks the name, opens it unsaved with its front matter, and Save makes it", async () => {
    const pane = await agentsTab();
    fireEvent.click(within(pane).getByRole("button", { name: "New agent" }));
    const form = within(pane).getByRole("form", { name: "New agent" });
    fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), { target: { value: "Test Writer" } });
    fireEvent.click(within(form).getByRole("button", { name: "Make" }));
    expect(within(form).getByText("A name of lowercase letters, digits and hyphens, at most 64.")).toBeDefined();
    fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), { target: { value: "test-writer" } });
    fireEvent.click(within(form).getByRole("button", { name: "Make" }));
    const box = within(pane).getByRole("textbox", { name: "The agent test-writer" }) as HTMLTextAreaElement;
    expect(box.value).toBe(newAgentText("test-writer"));
    expect(within(pane).getByText("New: test-writer.md, written on Save")).toBeDefined();
    fireEvent.click(within(pane).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("agentSave project/test-writer ") && c.endsWith(" null"))).toBe(true));
    expect(fake.agentFiles["project/test-writer"]?.text).toBe(newAgentText("test-writer"));
  });

  test("a new agent a session proposed, accepted, opens its tab unsaved", async () => {
    await beside();
    act(() => fake.emitAgentEdit({ project: projectKey(), file: { scope: "project", name: "doc-writer" }, text: "---\nname: doc-writer\n---\nWrite docs.\n" }));
    const pane = await screen.findByRole("region", { name: /^Agents for / });
    const box = (await within(pane).findByRole("textbox", { name: "The agent doc-writer" })) as HTMLTextAreaElement;
    expect(box.value).toContain("Write docs.");
    expect(within(pane).getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(false);
  });

  test("switching tabs keeps an agent's unsaved text, and its tab says so", async () => {
    const pane = await agentsTab();
    await editReviewer(pane, "Kept.\n");
    fireEvent.click(screen.getByRole("tab", { name: "CLAUDE.md" }));
    fireEvent.click(await screen.findByRole("tab", { name: "Agents *" }));
    const again = await screen.findByRole("region", { name: /^Agents for / });
    expect((within(again).getByRole("textbox", { name: "The agent reviewer" }) as HTMLTextAreaElement).value).toBe("Kept.\n");
  });
});
