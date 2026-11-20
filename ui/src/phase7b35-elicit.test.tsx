// Phase 7b.35: an MCP server's question to the user (MCP elicitation), on a card with its form,
// as probe p54 recorded it (2.1.325).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { ElicitationCard } from "./generated/core";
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

/** p54's form. */
const P54: Omit<ElicitationCard, "requestId" | "sinceMs"> = {
  server: "hive-ask",
  message: "Which colour should the probe use?",
  fields: [
    {
      name: "colour",
      title: "Colour",
      description: null,
      required: true,
      kind: {
        kind: "choice",
        options: ["red", "green", "blue"].map((c) => ({ value: c, label: c })),
        default: null,
      },
    },
    { name: "note", title: "Note", description: "Anything else.", required: false, kind: { kind: "text", format: null, minLength: null, maxLength: null, default: null } },
    { name: "count", title: "Count", description: null, required: false, kind: { kind: "number", integer: true, minimum: null, maximum: null, default: 2 } },
    { name: "loud", title: "Loud", description: null, required: false, kind: { kind: "boolean", default: null } },
  ],
};

async function asked(): Promise<{ session: string; card: HTMLElement }> {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  const view = useHive.getState().view;
  const session = view.kind === "session" ? view.session : "";
  act(() => void fake.live.elicit(session, P54));
  return { session, card: await screen.findByRole("region", { name: "hive-ask asks" }) };
}

describe("an MCP server's question", () => {
  test("its form shows, filled in it goes to the server as values of each field's kind", async () => {
    const { card } = await asked();
    expect(card.textContent).toContain("Which colour should the probe use?");
    expect(card.textContent).toContain("Anything else.");
    fireEvent.change(within(card).getByLabelText("Colour (required)"), { target: { value: "green" } });
    fireEvent.change(within(card).getByLabelText("Note"), { target: { value: "from Hive" } });
    fireEvent.click(within(card).getByLabelText("Loud"));
    expect((within(card).getByLabelText("Count") as HTMLInputElement).value).toBe("2");
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "hive-ask asks" })).toBeNull());
    expect(fake.elicitReplies).toEqual([
      {
        kind: "accept",
        values: [
          { name: "colour", value: { kind: "text", value: "green" } },
          { name: "note", value: { kind: "text", value: "from Hive" } },
          { name: "count", value: { kind: "number", value: 2 } },
          { name: "loud", value: { kind: "boolean", value: true } },
        ],
      },
    ]);
  });

  test("a form core refuses says why, and the card stays to put right", async () => {
    const { card } = await asked();
    fireEvent.click(within(card).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(useHive.getState().error).toContain("Colour must be filled in"));
    expect(screen.getByRole("region", { name: "hive-ask asks" })).toBeTruthy();
  });

  test("Decline says no, and the session no longer needs you for it", async () => {
    const { card } = await asked();
    fireEvent.click(within(card).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "hive-ask asks" })).toBeNull());
    expect(fake.elicitReplies).toEqual([{ kind: "decline" }]);
  });
});
