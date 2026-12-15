// A project's header shows one Spend chip (the user's report, 2026-12-14: the header showed eight,
// each a total read at another moment). The chip and the Repo button were siblings under the same
// key, the project: as the header moved to another project, React looked the old ones up by key,
// one of the two hid the other, and the hidden chip was never taken out of the page.

import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";
import { NotesButtons } from "./chrome/Notes";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const A = "E:/a";
const B = "E:/b";

const notes = (name: string) => ({ text: "", link: `http://localhost:8080/w/${name}`, commands: [], pressEnter: true, repo: `https://git.localhost/g/${name}` });

beforeEach(() => {
  useHive.setState(initial, true);
  const fake = createFake({ now: Date.now() });
  fake.spends[A] = { spend: { micros: 5_000_000, models: [], counted: 1, leftOut: 0 }, sessions: [] };
  fake.spends[B] = { spend: { micros: 7_000_000, models: [], counted: 1, leftOut: 0 }, sessions: [] };
  setIpc(fake);
  useHive.setState({ notes: { [A]: notes("a"), [B]: notes("b") } });
});

afterEach(() => cleanup());

const chips = () => [...document.querySelectorAll(".spend")].map((s) => s.textContent);

test("one Spend chip, however often the header moves between projects with a Repo link", async () => {
  const { rerender } = render(<NotesButtons project={A} />);
  await waitFor(() => expect(screen.getByRole("button", { name: "$5.00" })).toBeTruthy());
  for (const project of [B, A, B]) {
    rerender(<NotesButtons project={project} />);
    await waitFor(() => expect(screen.getByRole("button", { name: project === A ? "$5.00" : "$7.00" })).toBeTruthy());
  }
  expect(chips()).toEqual(["$7.00"]);
});
