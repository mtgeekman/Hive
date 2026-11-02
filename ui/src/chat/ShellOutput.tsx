// A shell's output as it grows: a background shell's in its sheet, and a running foreground call's
// in the inspector (item 156). Both are the file the CLI writes the task's output to.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorText, ipc } from "../ipc";

/** How often a running job is read again. */
export const FOLLOW_MS = 1000;
/** The most of a shell's output the sheet keeps, in characters: its end. */
export const OUTPUT_KEPT = 200_000;

/** A shell's output: its end, then what it adds while it runs. */
export function ShellOutput({ session, task, running }: { session: string; task: string; running: boolean }) {
  const [shown, setShown] = useState<{ text: string; cut: boolean } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const next = useRef<number | null>(null);
  const reading = useRef(false);
  const scroller = useRef<HTMLPreElement>(null);
  const atEnd = useRef(true);
  useEffect(() => {
    let current = true;
    const read = () => {
      if (reading.current) return;
      reading.current = true;
      const from = next.current;
      ipc()
        .taskOutput(session, task, from)
        .then(
          (out) => {
            if (!current) return;
            // A first read, or a file written again, starts the text afresh.
            const fresh = from === null || out.from !== from;
            setShown((was) => {
              const whole = fresh || !was ? out.text : was.text + out.text;
              const over = whole.length > OUTPUT_KEPT;
              // Trimmed as it grows, its start is gone as surely as one never read (review RV7).
              const cut = (fresh || !was ? out.cut : was.cut) || over;
              return { text: over ? whole.slice(whole.length - OUTPUT_KEPT) : whole, cut };
            });
            setProblem(null);
            // Nothing read to byte 0 is a file not written yet (or empty): once it is, it is read
            // from its end, not streamed from its start (review RV8).
            next.current = out.to === 0 ? null : out.to;
          },
          (e: unknown) => {
            if (current) setProblem(errorText(e));
          },
        )
        .finally(() => {
          reading.current = false;
        });
    };
    read();
    const timer = running ? setInterval(read, FOLLOW_MS) : null;
    return () => {
      current = false;
      if (timer) clearInterval(timer);
    };
  }, [session, task, running]);
  // New output keeps the end in view, unless the user scrolled up to read.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, [shown]);
  if (problem && shown === null) return <p className="sheet-empty">Hive could not read the output: {problem}</p>;
  if (shown === null) return <p className="sheet-empty">Reading the output…</p>;
  return (
    <>
      {shown.cut && <p className="sheet-note">The start of the output is not shown.</p>}
      {shown.text === "" ? (
        <p className="sheet-empty">{running ? "No output yet." : "No output."}</p>
      ) : (
        <pre
          ref={scroller}
          className="tool-output sheet-output"
          onScroll={(e) => {
            const el = e.currentTarget;
            atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
        >
          {shown.text}
        </pre>
      )}
      {problem && <p className="sheet-empty">Hive could not read more of the output: {problem}</p>}
    </>
  );
}
