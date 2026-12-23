import { useState } from "react";
import { api, type Mic } from "./api";

/** Which microphone is on, for as long as one is. */
export function MicBar(props: { mic?: Mic; nameOf: (peer: string) => string; refresh: () => Promise<void> }) {
  const { mic, nameOf, refresh } = props;
  const [seen, setSeen] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  /** What to choose in other programs. Null when this computer has no virtual cable. */
  const [cable, setCable] = useState<string | null>();
  if (!mic) return null;
  const { outgoing, incoming, way } = mic;
  const note = mic.note && !outgoing ? mic.note : null;
  const text = note && JSON.stringify(note);
  if (!outgoing && !incoming && (!text || text === seen)) return null;
  const use = async (next: Mic["way"]) => {
    setBusy(true);
    setError(undefined);
    setCable(undefined);
    try {
      const name = await api.micUse(next);
      if (next === "cable") setCable(name);
    } catch (reason) {
      setError(String(reason));
    }
    await refresh();
    setBusy(false);
  };
  return (
    <section className="card files" aria-label="Microphone">
      {outgoing && (
        <div className="line">
          <span className="grow" role="status"><b>{nameOf(outgoing)}</b> can hear your microphone.</span>
          <button onClick={() => void api.micStop().then(refresh)}>Turn off</button>
        </div>
      )}
      {incoming && (
        <div className="line">
          <span className="grow" role="status"><b>{nameOf(incoming)}</b> lets you hear its microphone.</span>
          <button onClick={() => void api.micDecline().then(refresh)}>Decline</button>
          {way !== "cable" && (
            <button disabled={busy} title="For Zoom, Meet and other programs on this computer" onClick={() => void use("cable")}>Use as microphone</button>
          )}
          {way === "speakers" ? (
            <button disabled={busy} onClick={() => void use("off")}>Stop listening</button>
          ) : (
            <button className="primary" disabled={busy} title="With both computers in one room it can whistle" onClick={() => void use("speakers")}>Listen</button>
          )}
        </div>
      )}
      {incoming && way === "cable" && (
        <div className="line">
          <span className="grow" role="status">Choose <b>{cable ?? "the virtual cable"}</b> as the microphone in Zoom, Meet or another program.</span>
          <button disabled={busy} onClick={() => void use("off")}>Stop</button>
        </div>
      )}
      {incoming && way !== "cable" && cable === null && (
        <div className="line">
          <span className="grow" role="status">This takes a free virtual cable, which is not part of NEXUS. Install it from its page, restart this computer if it asks, then try again.</span>
          <button onClick={() => setCable(undefined)}>Close</button>
          <button className="primary" onClick={() => void api.micCablePage().catch((reason) => setError(String(reason)))}>Open its page</button>
        </div>
      )}
      {incoming && error && (
        <div className="line">
          <span className="grow" role="alert">{error}</span>
          <button onClick={() => setError(undefined)}>Close</button>
        </div>
      )}
      {note && text !== seen && (
        <div className="line">
          <span className="grow" role="status">Microphone for {nameOf(note.peer)}: {note.text}.</span>
          <button onClick={() => setSeen(text!)}>Close</button>
        </div>
      )}
    </section>
  );
}
