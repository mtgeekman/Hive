import { useEffect } from "react";
import { Banners } from "./chrome/Banners";
import { Header } from "./chrome/Header";
import { HiveView } from "./hive/HiveView";
import { Palette } from "./palette/Palette";
import { SessionView } from "./session/SessionView";
import { useHive } from "./store";
import "./shell.css";

/**
 * The window: header, banners, and the view. The Hive view stays mounted while a session shows,
 * so going back keeps its pan and zoom and costs nothing (pillar 2).
 */
export function App() {
  const start = useHive((s) => s.start);
  const view = useHive((s) => s.view);
  const paletteOpen = useHive((s) => s.paletteOpen);
  const setPaletteOpen = useHive((s) => s.setPaletteOpen);
  const back = useHive((s) => s.back);

  useEffect(() => start(), [start]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey && (e.key === "k" || e.key === "K")) {
        e.preventDefault();
        setPaletteOpen(true);
      } else if (e.key === "Escape" && view.kind === "session" && !paletteOpen) {
        back();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [view.kind, paletteOpen, setPaletteOpen, back]);

  return (
    <div className="app">
      <Header />
      <Banners />
      <div className="view" hidden={view.kind !== "hive"}>
        <HiveView active={view.kind === "hive"} />
      </div>
      {view.kind === "session" && (
        <div className="view">
          <SessionView />
        </div>
      )}
      {paletteOpen && <Palette />}
    </div>
  );
}
