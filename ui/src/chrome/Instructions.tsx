// The Agent Instructions room (item 206): one pane beside a session for the files that tell Claude
// how to work, the CLAUDE.md files, the skills and the agents, each a tab, opened by one button.
// One tab shows at a time; switching keeps what another held unsaved, as leaving a project does,
// and the button's star says so. Each session keeps which tab was open (items 190, 193). In the
// Focus view, which has no room for a pane, the button opens the CLAUDE.md dialog alone. Since 7b.36
// (the user's request of 2026-11-24) the room is one of the side panes beside a session, as Active
// agents, Tasks, Git and Preview are: one shows at a time, their buttons take turns, it takes their
// width, and Esc leaves it be.

import { useHive } from "../store";
import { Tip } from "./Tip";

export type InstructionsTab = "claudeMd" | "skills" | "agents";

const TABS: { tab: InstructionsTab; label: string }[] = [
  { tab: "claudeMd", label: "CLAUDE.md" },
  { tab: "skills", label: "Skills" },
  { tab: "agents", label: "Agents" },
];

/** The room's tabs, at the head of whichever pane shows. */
export function InstructionsTabs({ project, current }: { project: string; current: InstructionsTab }) {
  const openClaudeMd = useHive((s) => s.openClaudeMd);
  const openSkills = useHive((s) => s.openSkills);
  const openAgents = useHive((s) => s.openAgents);
  const claudeMdHeld = useHive((s) => s.claudeMdHeld[project] === true);
  const skillsHeld = useHive((s) => s.skillsHeld[project] === true);
  const agentsHeld = useHive((s) => s.agentsHeld[project] === true);
  const held = { claudeMd: claudeMdHeld, skills: skillsHeld, agents: agentsHeld };
  const open = { claudeMd: openClaudeMd, skills: openSkills, agents: openAgents };
  return (
    <div role="tablist" aria-label="Agent Instructions" className="instructions-tabs">
      {TABS.map(({ tab, label }) => (
        <button
          key={tab}
          type="button"
          role="tab"
          className="button"
          aria-selected={tab === current}
          onClick={() => {
            if (tab !== current) open[tab](project);
          }}
        >
          {label}
          {tab !== current && held[tab] ? " *" : ""}
        </button>
      ))}
    </div>
  );
}

/**
 * The room's head: its tabs, and a close as the git pane's (7b.36, the user's request of
 * 2026-11-24: one of the side panes, not a dialog over them, so no Esc). Closing with unsaved text
 * still asks first; another pane's button opening keeps the text instead, as a switch of tabs does.
 */
export function InstructionsHead({ project, current, onClose }: { project: string; current: InstructionsTab; onClose: () => void }) {
  return (
    <div className="commands-head">
      <InstructionsTabs project={project} current={current} />
      <Tip text="Close Agent Instructions; the header's button opens it again">
        <button type="button" className="pane-close" aria-label="Close Agent Instructions" onClick={onClose}>
          ×
        </button>
      </Tip>
    </div>
  );
}

/** What the Agent Instructions button shows and does: the pane it has open, unsaved text, its toggle. */
export function useInstructions(project: string): { showing: InstructionsTab | null; held: boolean; toggle: () => void; beside: boolean } {
  const beside = useHive((s) => s.view.kind === "session");
  const showing = useHive((s): InstructionsTab | null =>
    s.claudeMdOpen === project ? "claudeMd" : s.skillsOpen === project ? "skills" : s.agentsOpen === project ? "agents" : null,
  );
  const held = useHive((s) => s.claudeMdHeld[project] === true || s.skillsHeld[project] === true || s.agentsHeld[project] === true);
  const last = useHive((s) => s.instructionsTab);
  const state = useHive.getState;
  const toggle = () => {
    const s = state();
    if (showing === "claudeMd") s.closeClaudeMd(false);
    else if (showing === "skills") s.closeSkills(false);
    else if (showing === "agents") s.closeAgents(false);
    // The Focus view draws only the CLAUDE.md dialog.
    else if (!beside || last === "claudeMd") s.openClaudeMd(project);
    else if (last === "skills") s.openSkills(project);
    else s.openAgents(project);
  };
  return { showing, held, toggle, beside };
}

export function InstructionsButton({ project }: { project: string }) {
  const { showing, held, toggle, beside } = useInstructions(project);
  return (
    <Tip text={beside ? "This project's CLAUDE.md and the global one, your skills and your agents" : "View or edit this project's CLAUDE.md and the global one"}>
      <button type="button" className="button" aria-pressed={showing !== null} onClick={toggle}>
        Agent Instructions{held ? " *" : ""}
      </button>
    </Tip>
  );
}
