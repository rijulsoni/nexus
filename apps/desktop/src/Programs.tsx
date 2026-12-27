import { useEffect, useState } from "react";
import { api, type Program } from "./api";
import { NOT_ALLOWED } from "./Browse";
import { ErrorNote } from "./ui";

const MB = 1024 ** 2;
const memory = (bytes: number) => (bytes >= 1000 * MB ? `${(bytes / 1024 / MB).toFixed(1)} GB` : `${Math.round(bytes / MB)} MB`);

/** What is open on another computer, and a way to close what hangs. */
export function ProgramsLine({ peer, name }: { peer: string; name: string }) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState<Program[]>();
  /** Those that were asked to close. If they are still there, only force helps. */
  const [asked, setAsked] = useState<number[]>([]);
  const [sure, setSure] = useState<number>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (!open) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      try {
        const found = await api.programs(peer);
        if (!current) return;
        setAll(found.sort((a, b) => Number(b.stuck) - Number(a.stuck) || b.processor - a.processor || b.memory - a.memory));
      } catch (reason) {
        if (!current) return;
        setAll(undefined);
        setError(String(reason));
        if (String(reason) === NOT_ALLOWED) return;
      }
      timer = setTimeout(() => void look(), 3000);
    };
    timer = setTimeout(() => void look());
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [open, peer]);

  function toggle() {
    setOpen(!open);
    setAll(undefined);
    setAsked([]);
    setSure(undefined);
    setError(undefined);
  }
  async function close(program: Program, force: boolean) {
    setError(undefined);
    setSure(undefined);
    try {
      await api.programClose(peer, program.id, program.name, force);
      if (force) setAll((now) => now?.filter((one) => one.id !== program.id));
      else setAsked((now) => [...now, program.id]);
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <div className="programs">
      <div className="line">
        <span className="stack">
          <strong>Programs</strong>
          <small role="status">{open && !all && !error ? "Looking…" : `What is open on ${name}, and what makes it slow`}</small>
        </span>
        <button onClick={toggle} aria-expanded={open}>{open ? "Hide" : "Show"}</button>
      </div>
      {open && all && (
        <ul aria-label={`Programs on ${name}`}>
          {all.map((program) => {
            const waiting = asked.includes(program.id);
            return (
              <li className="line" key={program.id}>
                {sure === program.id ? (
                  <>
                    <span role="alert">End {program.name} at once? What is not saved there is lost.</span>
                    <button onClick={() => setSure(undefined)}>Keep</button>
                    <button className="danger" onClick={() => void close(program, true)}>End it</button>
                  </>
                ) : (
                  <>
                    <span className="stack">
                      <strong>{program.name}</strong>
                      <small>
                        {program.stuck && <b>Not responding · </b>}
                        {waiting && "Asked to close. It may ask there about unsaved work · "}
                        {program.processor} % processor, {memory(program.memory)}
                      </small>
                    </span>
                    {waiting || program.stuck ? (
                      <button onClick={() => setSure(program.id)}>Force…</button>
                    ) : (
                      <button aria-label={`Close ${program.name}`} onClick={() => void close(program, false)}>Close</button>
                    )}
                  </>
                )}
              </li>
            );
          })}
          {!all.length && <li className="muted">No program is open there.</li>}
        </ul>
      )}
      <ErrorNote>
        {error &&
          (error === NOT_ALLOWED
            ? `First turn on “It may use this computer without asking” for this computer, in NEXUS on ${name}.`
            : `${error[0].toUpperCase()}${error.slice(1).replace(/\.$/, "")}.`)}
      </ErrorNote>
    </div>
  );
}
