// Phase 7b.21 item 206: the agents. A session's proposal on an agent, or a new agent, shows on a
// card of its own, the change formatted with its words marked; accepted, it goes to the editor
// unsaved.

import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { ProposalRow } from "./chat/LiveRows";
import type { ProposalCard, Proposed } from "./generated/core";

afterEach(() => cleanup());

const card = (change: Proposed): ProposalCard => ({ requestId: "r1", project: "E:/p", change, summary: "Adds a test writer.", sinceMs: 0 });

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
