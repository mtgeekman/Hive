import { useEffect } from "react";
import { working } from "./chat/live";
import { Banners } from "./chrome/Banners";
import { Header } from "./chrome/Header";
import { FocusView } from "./focus/FocusView";
import { HiveView } from "./hive/HiveView";
import { Palette } from "./palette/Palette";
import { ChatView } from "./chat/ChatView";
import { useHive } from "./store";
import "./shell.css";

/**
 * The window: header, banners, and the view. The Hive view stays mounted while a session shows,
 * so going back keeps its pan and zoom and costs nothing (pillar 2). The Focus view mounts only
 * while it shows, so it does no work behind another view (review RV5): its selection is in the
 * store, opening it reads its project from what core holds, and it reads again when what
 * should show changes.
 */
export function App() {
  const start = useHive((s) => s.start);
  const view = useHive((s) => s.view);
  const paletteOpen = useHive((s) => s.paletteOpen);
  const setPaletteOpen = useHive((s) => s.setPaletteOpen);
  const back = useHive((s) => s.back);
  const closeAsked = useHive((s) => s.closeAsked);
  const answerClose = useHive((s) => s.answerClose);

  useEffect(() => start(), [start]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey && (e.key === "k" || e.key === "K")) {
        e.preventDefault();
        setPaletteOpen(true);
      } else if (e.key === "Escape" && useHive.getState().closeAsked) {
        useHive.getState().answerClose(false);
      } else if (e.key === "Escape" && view.kind === "session" && !paletteOpen && !e.defaultPrevented) {
        // While the session in view works, Esc stops its turn (the canvas's "Esc to
        // interrupt"); otherwise it goes back to the hive (decided at the 5b open).
        const hive = useHive.getState();
        if (working(hive.live[view.session])) hive.interrupt(view.session);
        else back();
      } else if (e.key === "Escape" && view.kind === "focus" && !paletteOpen && !e.defaultPrevented) {
        back();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [view, paletteOpen, setPaletteOpen, back]);

  return (
    <div className="app">
      <Header />
      <Banners />
      <div className="view" hidden={view.kind !== "hive"}>
        <HiveView active={view.kind === "hive"} />
      </div>
      {view.kind === "focus" && (
        <div className="view">
          <FocusView key={view.project} project={view.project} />
        </div>
      )}
      {view.kind === "session" && (
        <div className="view">
          <ChatView />
        </div>
      )}
      {paletteOpen && <Palette />}
      {closeAsked && (
        <div className="dialog-backdrop">
          <div className="dialog" role="alertdialog" aria-modal="true" aria-labelledby="close-title">
            <h2 id="close-title">Close Hive?</h2>
            <p>A session is working or waiting on you. Closing Hive stops every session it runs.</p>
            <div className="dialog-actions">
              <button type="button" className="button" autoFocus onClick={() => answerClose(false)}>
                Keep Hive open
              </button>
              <button type="button" className="button danger" onClick={() => answerClose(true)}>
                Close Hive
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
