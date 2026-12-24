import { useState } from "react";
import { api, type Power } from "./api";
import { NOT_ALLOWED } from "./Browse";
import { ErrorNote } from "./ui";

/** Each of them ends control from here, so say what comes after. */
const KINDS: Record<Power, { label: string; after: string; done: string }> = {
  lock: { label: "Lock", after: "Someone has to unlock it there before you can use it again.", done: "It is locking." },
  sleep: { label: "Sleep", after: "You can’t wake it from here. Someone has to do that there.", done: "It is going to sleep." },
  restart: {
    label: "Restart",
    after: "Afterwards someone has to log in there before you can connect again. Programs with unsaved work can hold it up.",
    done: "It is restarting. If it stays connected, a program there is holding it up.",
  },
};

/** Locks another computer, puts it to sleep or restarts it. */
export function PowerLine(props: { peer: string; name: string }) {
  const [chosen, setChosen] = useState<Power>();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string>();
  const [error, setError] = useState<string>();

  function choose(what?: Power) {
    setChosen(what);
    setSaid(undefined);
    setError(undefined);
  }
  async function go(what: Power) {
    setBusy(true);
    try {
      await api.powerAsk(props.peer, what);
      choose();
      setSaid(KINDS[what].done);
    } catch (reason) {
      choose();
      const text = String(reason);
      setError(
        text === NOT_ALLOWED
          ? `First turn on “It may use this computer without asking” for this computer, in NEXUS on ${props.name}.`
          : `${text[0].toUpperCase()}${text.slice(1)}.`,
      );
    }
    setBusy(false);
  }

  return (
    <>
      {chosen ? (
        <div className="line fix" role="alert">
          <small>{KINDS[chosen].after}</small>
          <button disabled={busy} onClick={() => choose()}>Cancel</button>
          <button className="primary" disabled={busy} onClick={() => void go(chosen)}>
            {KINDS[chosen].label}
          </button>
        </div>
      ) : (
        <div className="line power">
          <span className="stack">
            <strong>Power</strong>
            <small role="status">{said ?? `For ${props.name}, from here`}</small>
          </span>
          {(Object.keys(KINDS) as Power[]).map((what) => (
            <button key={what} onClick={() => choose(what)}>
              {KINDS[what].label}
            </button>
          ))}
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
    </>
  );
}
