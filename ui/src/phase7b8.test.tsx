// Phase 7b.8: the eighth dogfooding batch. Each test names the item it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Tip, TIP_CHAIN, TIP_DELAY } from "./chrome/Tip";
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

afterEach(() => {
  cleanup();
});

/** Attaches a text file named `name` through the composer's picker. */
async function attachFile(name: string) {
  const picker = screen.getByLabelText("Attach files");
  fireEvent.change(picker, { target: { files: [new File(["hello"], name, { type: "text/plain" })] } });
  return within(await screen.findByRole("list", { name: "Attachments" })).findByText(name);
}

const attachments = () => screen.queryByRole("list", { name: "Attachments" });

describe("item 51: the composer keeps a session's attachments while another shows", () => {
  test("an attachment survives a switch to another session and back", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("notes.txt");

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    expect(attachments()).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(within(attachments()!).getByText("notes.txt")).toBeDefined();
  });

  // A rule pin: the composer clears what it sent, and submit forgets it too, so no one line kills it.
  test("a sent attachment is not given back on the return", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("sent.txt");
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(attachments()).toBeNull());

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
  });

  test("an attachment removed before the switch stays removed", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("dropped.txt");
    fireEvent.click(screen.getByRole("button", { name: "Remove dropped.txt" }));
    expect(attachments()).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
  });

  test("a message sent as the user leaves is not given back, its text or its attachment", async () => {
    let release = async () => {};
    const send = fake.send;
    fake.send = (target, message) =>
      new Promise<void>((done) => {
        release = () => send(target, message).then(done);
      });
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("leaving.txt");
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "on my way out" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    await release();
    // The send answers, and the composer that sent it finishes after it, before the return.
    await new Promise((settled) => setTimeout(settled, 0));

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe("");
  });
});

describe("item 50: Hive's own tooltip", () => {
  afterEach(() => vi.useRealTimers());

  const tipped = () =>
    render(
      <>
        <Tip text="Start a new session">
          <button type="button">+</button>
        </Tip>
        <Tip text="Fold the panel">
          <button type="button">F</button>
        </Tip>
      </>,
    );

  test("it shows after the delay on hover, describes the control, and goes on leaving", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    fireEvent.pointerEnter(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY - 1));
    expect(screen.queryByRole("tooltip")).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("Start a new session");
    expect(plus.getAttribute("aria-describedby")).toBe(tip.id);
    fireEvent.pointerLeave(plus);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(plus.getAttribute("aria-describedby")).toBeNull();
  });

  test("a pointer that leaves before the delay shows nothing", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    fireEvent.pointerEnter(plus);
    fireEvent.pointerLeave(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY * 2));
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  test("moving to the next control shows its tip at once, and not after the chain runs out", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    const fold = screen.getByRole("button", { name: "F" });
    fireEvent.pointerEnter(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    fireEvent.pointerLeave(plus);
    fireEvent.pointerEnter(fold);
    expect(screen.getByRole("tooltip").textContent).toBe("Fold the panel");
    fireEvent.pointerLeave(fold);
    act(() => vi.advanceTimersByTime(TIP_CHAIN));
    fireEvent.pointerEnter(plus);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  test("a press and Esc close it, and the control's own handlers still run", () => {
    vi.useFakeTimers();
    let clicked = 0;
    let entered = 0;
    render(
      <Tip text="Copy the command">
        <button type="button" onClick={() => clicked++} onPointerEnter={() => entered++}>
          Copy
        </button>
      </Tip>,
    );
    const copy = screen.getByRole("button", { name: "Copy" });
    fireEvent.pointerEnter(copy);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    fireEvent.pointerDown(copy);
    fireEvent.click(copy);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(clicked).toBe(1);
    expect(entered).toBe(1);
    act(() => vi.advanceTimersByTime(TIP_CHAIN));
    fireEvent.pointerEnter(copy);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    expect(document.querySelector(".tip")).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    // Gone, not only hidden: a role query skips a hidden tip.
    expect(document.querySelector(".tip")).toBeNull();
  });
});
