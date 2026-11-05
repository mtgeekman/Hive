// The Focus view's glossary, from the design canvas: what each ring icon, outline and session
// state means. Collapsible; open or closed for the run.

import type { ReactNode } from "react";
import { useHive } from "../store";
import { JobIcon } from "./Cluster";

function Entry({ hex, name, children }: { hex: ReactNode; name: string; children: ReactNode }) {
  return (
    <div className="glossary-entry">
      {hex}
      <div className="glossary-text">
        <span className="glossary-name">{name}</span>
        <span className="glossary-what">{children}</span>
      </div>
    </div>
  );
}

function Hex({ className, children }: { className: string; children?: ReactNode }) {
  return (
    <span className={`ring-hex glossary-hex ${className} hex`} aria-hidden="true">
      <span className="ring-fill hex">{children}</span>
    </span>
  );
}

export function Glossary() {
  const open = useHive((s) => s.glossaryOpen);
  const setOpen = useHive((s) => s.setGlossaryOpen);
  return (
    <details className="glossary" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <svg className="chev" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" aria-hidden="true">
          <path d="M9 6l6 6-6 6" />
        </svg>
        Glossary: reading a session and its ring
      </summary>
      <div className="glossary-grid">
        <div className="glossary-column">
          <h3>Side job type · the icon</h3>
          <Entry name="Skill" hex={<Hex className="kind"><JobIcon kind="skill" /></Hex>}>
            A skill Claude loaded, like doc-reconcile or code-review. Most run in the session itself and end with their turn; one that forks runs as a subagent and ends with it.
          </Entry>
          <Entry name="Subagent" hex={<Hex className="kind"><JobIcon kind="agent" /></Hex>}>
            A helper agent Claude started for one focused job, like Explore mapping callers before a refactor. Only subagents sit in the ring; skills and background shells are listed in the details panel.
          </Entry>
          <Entry name="Background shell" hex={<Hex className="kind"><JobIcon kind="shell" /></Hex>}>
            A command left running in the background, or a Monitor watching one, like a test watcher.
          </Entry>
        </div>
        <div className="glossary-column">
          <h3>Side job state · the outline</h3>
          <Entry name="Running" hex={<Hex className="running" />}>
            Working right now. The outline pulses until it finishes.
          </Entry>
          <Entry name="Done" hex={<Hex className="done" />}>
            Finished and reported back to the session.
          </Entry>
          <Entry name="Failed" hex={<Hex className="failed" />}>
            Ended with an error. Select the session to see which.
          </Entry>
          <Entry name="Stopped" hex={<Hex className="stopped" />}>
            Ended without finishing: stopped, or its process ended before it reported.
          </Entry>
          <Entry name="Open slot, or more" hex={<Hex className="more">+2</Hex>}>
            Six subagents fit around a session. With more, the last slot counts the rest, and the details panel lists every side job.
          </Entry>
        </div>
        <div className="glossary-column">
          <h3>The session in the middle</h3>
          <Entry name="Needs you" hex={<span className="glossary-core needs hex" aria-hidden="true" />}>
            Waiting on a permission request. Always amber, whatever its age.
          </Entry>
          <Entry name="Recently active" hex={<span className="glossary-core fresh hex" aria-hidden="true" />}>
            A bright outline. Like project tiles, it fades toward grey the longer the session sits unused.
          </Entry>
          <Entry name="Asleep" hex={<span className="glossary-core quiet hex" aria-hidden="true" />}>
            No process runs it. Sending a message resumes it from the saved transcript.
          </Entry>
          <Entry name="Selected" hex={<span className="glossary-core picked hex" aria-hidden="true" />}>
            The halo marks the session shown in the panel.
          </Entry>
        </div>
      </div>
      <p className="glossary-hint">
        Hover a ring hex for its name and run time. Click a session to see its details; double-click opens its chat. Drag a
        session to any open cell, or onto another to swap them; Shift and the arrow keys move the focused one.
      </p>
    </details>
  );
}
