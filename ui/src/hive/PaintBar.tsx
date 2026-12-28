import { useEffect, useRef } from "react";
import { REGION_NAME_MAX } from "./paint";

type Props = {
  editing: boolean;
  name: string;
  cells: number;
  onName(name: string): void;
  onSave(): void;
  onCancel(): void;
  onDelete(): void;
};

/** Painting a region: its name, how many cells it has, and save, cancel or delete. */
export function PaintBar({ editing, name, cells, onName, onSave, onCancel, onDelete }: Props) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!editing) input.current?.focus();
  }, [editing]);
  const ready = name.trim() !== "" && cells > 0;
  return (
    <div className="paint-bar" role="toolbar" aria-label={editing ? "Edit region" : "New region"}>
      <label className="sr-only" htmlFor="region-name">
        Region name
      </label>
      <input
        id="region-name"
        ref={input}
        className="text-input"
        placeholder="Region name"
        maxLength={REGION_NAME_MAX}
        value={name}
        onChange={(e) => onName(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && ready) onSave();
          if (e.key !== "Escape") return;
          // Only the painting ends, not the Messages pane too.
          e.preventDefault();
          onCancel();
        }}
      />
      <span>
        {cells} {cells === 1 ? "cell" : "cells"}. Drag across cells to paint, Shift-drag to erase, Space-drag
        to pan.
      </span>
      {editing && (
        <button type="button" className="button" onClick={onDelete}>
          Delete region
        </button>
      )}
      <button type="button" className="button" onClick={onCancel}>
        Cancel
      </button>
      <button type="button" className="button accent" onClick={onSave} disabled={!ready}>
        Save region
      </button>
    </div>
  );
}
