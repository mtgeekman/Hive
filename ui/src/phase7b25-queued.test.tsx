// Phase 7b.25, item 256 (decided with the user 2026-11-10): a message sent while Claude works waits
// behind the turn ("Sending…"), and its bubble offers Edit, Cancel and Send now. Cancel withdraws
// it (probe p49), Edit withdraws it and gives it back to the box above the draft, and Send now asks
// the CLI to answer it at once (probe p50). Core's half is `crates/hive-core/tests/phase7b25.rs`.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { forgetSent } from "./chat/Attached";
import { forgetComposers } from "./chat/Composer";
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
  forgetComposers();
});

afterEach(() => cleanup());

const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

function send(text: string) {
  fireEvent.change(box(), { target: { value: text } });
  fireEvent.keyDown(box(), { key: "Enter" });
}

/** A session whose turn runs, with a second message waiting behind it: that message's bubble. */
async function waiting() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  send("run the long job");
  await screen.findByRole("button", { name: "Stop" });
  send("lets start with the probe.");
  const text = await screen.findByText("lets start with the probe.");
  return text.closest(".prompt-bubble") as HTMLElement;
}

const uuidOf = () => {
  const live = Object.values(useHive.getState().live).find((l) => l.sent.some((s) => s.text === "lets start with the probe."))!;
  return { session: live.session, uuid: live.sent.find((s) => s.text === "lets start with the probe.")!.uuid };
};

describe("a message waiting behind a running turn", () => {
  test("offers Edit, Cancel and Send now; the message that started the turn offers none", async () => {
    const bubble = await waiting();
    for (const name of ["Edit", "Cancel", "Send now"]) expect(within(bubble).getByRole("button", { name })).toBeTruthy();
    const first = screen.getByText("run the long job").closest(".prompt-bubble") as HTMLElement;
    expect(within(first).queryByRole("button", { name: "Cancel" })).toBeNull();
  });

  test("Cancel withdraws it: the bubble goes, and nothing comes back to the box", async () => {
    const bubble = await waiting();
    const { session, uuid } = uuidOf();
    fireEvent.click(within(bubble).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(fake.calls).toContain(`cancelQueued ${session} ${uuid}`));
    await waitFor(() => expect(screen.queryByText("lets start with the probe.")).toBeNull());
    expect(box().value).toBe("");
  });

  test("Edit withdraws it and puts it in the box above the draft", async () => {
    const bubble = await waiting();
    fireEvent.change(box(), { target: { value: "and one more thing" } });
    fireEvent.click(within(bubble).getByRole("button", { name: "Edit" }));
    await waitFor(() => expect(box().value).toBe("lets start with the probe.\n\nand one more thing"));
    expect(screen.queryByText("lets start with the probe.", { selector: ".prompt-text" })).toBeNull();
  });

  test("Edit on one the turn already took in says so and gives nothing back", async () => {
    const bubble = await waiting();
    fake.live.takenIn.add(uuidOf().uuid);
    fireEvent.click(within(bubble).getByRole("button", { name: "Edit" }));
    await waitFor(() => expect(useHive.getState().error).toContain("already reached Claude"));
    expect(box().value).toBe("");
    expect(screen.getByText("lets start with the probe.")).toBeTruthy();
  });

  test("Send now asks the CLI to answer it at once, and its tip says what it stops", async () => {
    const bubble = await waiting();
    const { session, uuid } = uuidOf();
    const now = within(bubble).getByRole("button", { name: "Send now" });
    fireEvent.click(now);
    await waitFor(() => expect(fake.calls).toContain(`sendNow ${session} ${uuid}`));
    fireEvent.pointerEnter(now);
    expect((await screen.findByRole("tooltip")).textContent).toContain("Stops what Claude is doing");
  });
});

describe("the 7b.25 review's finding 9", () => {
  test("Edit is off when this window does not hold the message's attachments, and says why; Cancel still works", async () => {
    const bubble = await waiting();
    const { session, uuid } = uuidOf();
    // As a message sent from another window, or before a restart: attachments counted, none kept.
    forgetSent();
    const live = useHive.getState().live[session]!;
    useHive.setState({
      live: { ...useHive.getState().live, [session]: { ...live, sent: live.sent.map((m) => (m.uuid === uuid ? { ...m, attachments: 2 } : m)) } },
    });
    const edit = within(bubble).getByRole("button", { name: "Edit" }) as HTMLButtonElement;
    await waitFor(() => expect(edit.disabled).toBe(true));
    expect(edit.title).toContain("attachments");
    expect((within(bubble).getByRole("button", { name: "Cancel" }) as HTMLButtonElement).disabled).toBe(false);
  });
});
