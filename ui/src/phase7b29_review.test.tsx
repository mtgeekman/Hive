// 7b.29's review, in the UI: a draft that switches engine (findings 1 to 3), a Codex model's
// effort (finding 6, the UI's half) and the box's focus across the rename (finding 5).

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Composer, forgetComposers } from "./chat/Composer";
import { codexChoice, targetFor } from "./chat/live";
import { createFake, type Fake, SAMPLE_CODEX } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
});

/** A new Claude draft whose process is warm, as the box's focus leaves it; its id. */
async function warmClaudeDraft(): Promise<string> {
  let id = "";
  await act(async () => {
    useHive.getState().start();
    await new Promise((r) => setTimeout(r, 0));
  });
  act(() => {
    id = useHive.getState().newSession("E:/p", "E:/p");
    useHive.setState({ codexModels: SAMPLE_CODEX });
  });
  act(() => useHive.getState().setEffort(id, "high"));
  await act(async () => {
    await fake.warm(targetFor(id, "E:/p", useHive.getState().drafts[id], useHive.getState().choices[id]));
  });
  await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("live"));
  return id;
}

describe("7b.29 review: a draft that switches engine", () => {
  test("finding 1: the Codex pickers show what the session will start on, not the warm Claude process's", async () => {
    const id = await warmClaudeDraft();
    render(<Composer session={id} />);
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-luna")));
    // Whether or not the warm process has gone yet, its Claude mode is no preset.
    expect((screen.getByRole("combobox", { name: "Permission mode" }) as HTMLSelectElement).value).toBe("workspace-write");
    await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("asleep"));
    expect((screen.getByRole("combobox", { name: "Effort" }) as HTMLSelectElement).value).toBe("");
  });

  test("finding 2: the old engine's warm process is stopped, so no pick reaches it", async () => {
    const id = await warmClaudeDraft();
    // The shell's stop is a round trip: until it answers, the process still reads live.
    const stop = fake.stopSession.bind(fake);
    fake.stopSession = async (session) => {
      await new Promise((r) => setTimeout(r, 20));
      return stop(session);
    };
    act(() => {
      useHive.getState().setModel(id, codexChoice("gpt-5.6-luna"));
      // Picked before the stop is through: the Claude process still reads live.
      useHive.getState().setEffort(id, "low");
    });
    expect(fake.calls).not.toContain(`setEffort ${id} low`);
    await vi.waitFor(() => expect(fake.calls).toContain(`stopSession ${id}`));
    await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("asleep"));
    act(() => useHive.getState().setMode(id, "read-only"));
    expect(fake.calls).not.toContain(`setMode ${id} read-only`);
    expect(fake.calls).not.toContain(`setModel ${id} gpt-5.6-luna`);
    // Old valid input: a model of the same engine is not a switch, and nothing is stopped.
    const stops = fake.calls.filter((c) => c === `stopSession ${id}`).length;
    act(() => useHive.getState().setModel(id, codexChoice("gpt-6-luna")));
    expect(fake.calls.filter((c) => c === `stopSession ${id}`)).toHaveLength(stops);
  });

  test("finding 3: once a message has gone, the draft's engine is its own", async () => {
    const id = await warmClaudeDraft();
    await act(async () => {
      await useHive.getState().send(id, "hello", []);
    });
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-luna")));
    expect(useHive.getState().drafts[id]?.engine).toBeUndefined();
    expect(useHive.getState().choices[id]?.model ?? null).toBeNull();
    expect(useHive.getState().error).toContain("Continue on another model");
    // The other way: a Codex draft whose message waits for its thread stays Codex's.
    act(() =>
      useHive.setState({
        error: null,
        drafts: { d2: { project: "E:/p", cwd: "E:/p", start: { kind: "new" }, engine: "codex" } },
        choices: { d2: { model: "gpt-5.6-luna", effort: null, mode: null, local: null } },
        live: { ...useHive.getState().live, d2: { ...useHive.getState().live[id]!, session: "d2" } },
      }),
    );
    act(() => useHive.getState().setModel("d2", "opus"));
    expect(useHive.getState().drafts.d2?.engine).toBe("codex");
    expect(useHive.getState().choices.d2?.model).toBe("gpt-5.6-luna");
  });
});

describe("7b.29 review: a Codex model's effort", () => {
  test("finding 6: another Codex model starts at its own default effort", () => {
    act(() =>
      useHive.setState({
        drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } },
        choices: { t1: { model: "gpt-5.6-terra", effort: "ultra", mode: null, local: null } },
        codexModels: SAMPLE_CODEX,
      }),
    );
    act(() => useHive.getState().setModel("t1", codexChoice("gpt-5.6-luna")));
    expect(useHive.getState().choices.t1).toMatchObject({ model: "gpt-5.6-luna", effort: null });
  });
});

describe("7b.29 review: the box across the rename", () => {
  test("finding 5: a box that had the focus has it again under the thread's id", () => {
    let id = "";
    act(() => {
      id = useHive.getState().newSession("E:/p", "E:/p");
    });
    const { unmount } = render(<Composer session={id} />);
    const box = screen.getByRole("textbox", { name: "Message" });
    box.focus();
    expect(document.activeElement).toBe(box);
    act(() => useHive.getState().renamed(id, "codex-thread-7"));
    unmount();
    render(<Composer session="codex-thread-7" />);
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Message" }));
  });

  test("finding 5, old valid input: a box that did not have the focus does not take it", () => {
    let id = "";
    act(() => {
      id = useHive.getState().newSession("E:/p", "E:/p");
    });
    const { unmount } = render(<Composer session={id} />);
    act(() => useHive.getState().renamed(id, "codex-thread-8"));
    unmount();
    render(<Composer session="codex-thread-8" />);
    expect(document.activeElement).not.toBe(screen.getByRole("textbox", { name: "Message" }));
  });
});

describe("7b.29 re-review", () => {
  /** The shell answers the stop at once, and the process's end comes as an event later. */
  function slowEnd() {
    const stop = fake.stopSession.bind(fake);
    fake.stopSession = async (session) => {
      setTimeout(() => void stop(session), 30);
    };
  }

  test("RR1: no pick reaches the old process until it reads asleep, the stop answered or not", async () => {
    const id = await warmClaudeDraft();
    slowEnd();
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-luna")));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 5));
    });
    expect(useHive.getState().live[id]?.process.kind).toBe("live");
    act(() => useHive.getState().setEffort(id, "low"));
    expect(fake.calls).not.toContain(`setEffort ${id} low`);
    await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("asleep"));
    // Once it reads ended, the new engine's process hears picks.
    await act(async () => {
      await fake.warm(targetFor(id, "E:/p", useHive.getState().drafts[id], useHive.getState().choices[id]));
    });
    await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("live"));
    act(() => useHive.getState().setMode(id, "read-only"));
    expect(fake.calls).toContain(`setMode ${id} read-only`);
  });

  test("RR1: a stop that fails leaves the draft on the engine it had", async () => {
    const id = await warmClaudeDraft();
    fake.stopSession = () => Promise.reject("The session has no process running.");
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-luna")));
    await vi.waitFor(() => expect(useHive.getState().error).toContain("no process running"));
    expect(useHive.getState().drafts[id]?.engine).toBeUndefined();
    expect(useHive.getState().choices[id]).toMatchObject({ model: null, effort: "high" });
    // Back on Claude, a pick reaches its process again.
    act(() => useHive.getState().setEffort(id, "low"));
    expect(fake.calls).toContain(`setEffort ${id} low`);
  });

  test("RR2: the effort picker shows the Codex model's levels while the old process ends", async () => {
    const id = await warmClaudeDraft();
    slowEnd();
    render(<Composer session={id} />);
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-terra")));
    expect(useHive.getState().live[id]?.process.kind).toBe("live");
    expect((screen.getByRole("combobox", { name: "Effort" }) as HTMLSelectElement).value).toBe("");
    expect([...screen.getByRole("combobox", { name: "Effort" }).querySelectorAll("option")].map((o) => o.textContent)).toContain("Ultra effort");
    await vi.waitFor(() => expect(useHive.getState().live[id]?.process.kind).toBe("asleep"));
  });

  test("RR3: the model a Codex session is on, picked again, keeps its effort", () => {
    act(() =>
      useHive.setState({
        drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } },
        facts: { t1: { model: "gpt-5.6-terra", context: null, branch: null, mode: null, files: [], jobs: [], lastReply: null, calls: [], codeMode: false } },
        choices: { t1: { model: null, effort: "high", mode: null, local: null } },
        codexModels: SAMPLE_CODEX,
      }),
    );
    act(() => useHive.getState().setModel("t1", codexChoice("gpt-5.6-terra")));
    expect(useHive.getState().choices.t1).toMatchObject({ model: "gpt-5.6-terra", effort: "high" });
  });

  test("RR4: a focus mark no box took goes, and a later open takes no focus", async () => {
    let id = "";
    act(() => {
      id = useHive.getState().newSession("E:/p", "E:/p");
    });
    const { unmount } = render(<Composer session={id} />);
    screen.getByRole("textbox", { name: "Message" }).focus();
    act(() => useHive.getState().renamed(id, "codex-thread-5"));
    unmount();
    await new Promise((r) => setTimeout(r, 1100));
    render(<Composer session="codex-thread-5" />);
    expect(document.activeElement).not.toBe(screen.getByRole("textbox", { name: "Message" }));
  });
});

describe("7b.29 third round", () => {
  test("T1: a stop that fails after the draft moved on rolls nothing back", async () => {
    const id = await warmClaudeDraft();
    let fail: (why: string) => void = () => {};
    fake.stopSession = () => new Promise<void>((_, reject) => (fail = reject));
    act(() => useHive.getState().setModel(id, codexChoice("gpt-5.6-luna")));
    // The first message goes while the stop is pending, and the draft becomes its thread.
    await act(async () => {
      await useHive.getState().send(id, "hello", []);
    });
    await vi.waitFor(() => expect(useHive.getState().drafts["codex-thread-1"]).toBeDefined());
    await act(async () => {
      fail("The session has no process running.");
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(useHive.getState().drafts[id]).toBeUndefined();
    expect(useHive.getState().error).toContain("no process running");
  });

  test("T2: while a Codex process names no model, the rollout's does not count, as in core", () => {
    act(() =>
      useHive.setState({
        drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, engine: "codex" } },
        facts: { t1: { model: "gpt-5.6-terra", context: null, branch: null, mode: null, files: [], jobs: [], lastReply: null, calls: [], codeMode: false } },
        choices: { t1: { model: null, effort: "high", mode: null, local: null } },
        live: { t1: { ...structuredClone(useHive.getState().live.t1 ?? ({} as never)), session: "t1", process: { kind: "starting" }, model: null } as never },
        codexModels: SAMPLE_CODEX,
      }),
    );
    act(() => useHive.getState().setModel("t1", codexChoice("gpt-5.6-terra")));
    expect(useHive.getState().choices.t1).toMatchObject({ model: "gpt-5.6-terra", effort: null });
  });
});

void fireEvent;
