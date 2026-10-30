import { useState } from "react";
import { Tip } from "../chrome/Tip";
import type { HiddenProject } from "../generated/core";
import { LEGEND } from "./fade";

type Props = {
  outside: number;
  hidden: HiddenProject[];
  painting: boolean;
  onShow(key: string): void;
  onNewRegion(): void;
  onTidy(): void;
  onFit(): void;
  /** A new session in a folder Hive has no sessions for; its tile appears once it is written. */
  onAddProject(): void;
};

/** The fade legend, the region count, the hidden list and the view's actions. */
export function HiveFooter({ outside, hidden, painting, onShow, onNewRegion, onTidy, onFit, onAddProject }: Props) {
  const [listOpen, setListOpen] = useState(false);
  return (
    <footer className="footer">
      <span className="group">
        <span>Last active</span>
        {LEGEND.map((l) => (
          <span key={l.label} className="group" style={{ gap: 6 }}>
            <span className="legend-swatch" style={{ background: l.color }} />
            <span className="mono" style={{ fontSize: 11 }}>
              {l.label}
            </span>
          </span>
        ))}
      </span>
      <span>
        {outside === 1 ? "1 project sits outside any region" : `${outside} projects sit outside any region`}
      </span>
      <span className="end">
        <span>
          <kbd>Enter</kbd> open
        </span>
        {hidden.length > 0 && (
          <span className="popover-anchor">
            <button type="button" className="button" aria-expanded={listOpen} onClick={() => setListOpen(!listOpen)}>
              {hidden.length} hidden
            </button>
            {listOpen && (
              <div className="hidden-list" role="list" aria-label="Hidden projects">
                {hidden.map((p) => (
                  <div className="row" role="listitem" key={p.key}>
                    <span title={p.path ?? p.key}>{p.name}</span>
                    <button
                      type="button"
                      className="button"
                      onClick={() => {
                        onShow(p.key);
                        if (hidden.length === 1) setListOpen(false);
                      }}
                    >
                      Show
                    </button>
                  </div>
                ))}
              </div>
            )}
          </span>
        )}
        <Tip text="Fit every tile in view (Ctrl 0)">
          <button type="button" className="button" onClick={onFit}>
            Fit
          </button>
        </Tip>
        <Tip text="Add a folder as a project">
          <button type="button" className="button" onClick={onAddProject} disabled={painting}>
            Add project
          </button>
        </Tip>
        <Tip text="Paint a named area of the hive">
          <button type="button" className="button" onClick={onNewRegion} disabled={painting}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M12 3l7.8 4.5v9L12 21l-7.8-4.5v-9z" strokeDasharray="3 2.5" />
              <path d="M12 9v6M9 12h6" />
            </svg>
            New region
          </button>
        </Tip>
        <Tip text="Sort each region by most recent activity">
          <button type="button" className="button" onClick={onTidy} disabled={painting}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true">
              <path d="M12 3l7 4v8l-7 4-7-4V7z" />
              <path d="M12 9l2.6 1.5v3L12 15l-2.6-1.5v-3z" />
            </svg>
            Tidy by activity
          </button>
        </Tip>
      </span>
    </footer>
  );
}
