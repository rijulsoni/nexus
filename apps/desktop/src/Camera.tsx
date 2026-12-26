import { useEffect, useRef, useState } from "react";
import { api, readClean, writeClean, type Camera, type Named } from "./api";
import { place, Player } from "./screen";
import { Modal, Switch } from "./ui";

/** Which camera is on, for as long as one is. */
export function CameraBar(props: { camera?: Camera; nameOf: (peer: string) => string; onWatch: () => void; refresh: () => Promise<void> }) {
  const { camera, nameOf, refresh } = props;
  const [seen, setSeen] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [missing, setMissing] = useState(false);
  if (!camera) return null;
  const { outgoing, incoming } = camera;
  const note = camera.note && !outgoing ? camera.note : null;
  const use = async (on: boolean) => {
    setBusy(true);
    setError(undefined);
    setMissing(false);
    await api.cameraWebcam(on).then((there) => setMissing(!there), (reason) => setError(String(reason)));
    await refresh();
    setBusy(false);
  };
  const text = note && JSON.stringify(note);
  if (!outgoing && !incoming && (!text || text === seen)) return null;
  return (
    <section className="card files" aria-label="Camera">
      {outgoing && (
        <div className="line">
          <span className="grow" role="status">Your camera is on for <b>{nameOf(outgoing)}</b>.</span>
          <button onClick={() => void api.cameraStop().then(refresh)}>Turn off</button>
        </div>
      )}
      {incoming && (
        <div className="line">
          <span className="grow" role="status"><b>{nameOf(incoming)}</b> shows you its camera.</span>
          <button onClick={() => void api.cameraDecline().then(refresh)}>Decline</button>
          {camera.webcam_supported && !camera.webcam && (
            <button disabled={busy} onClick={() => void use(true)}>{busy ? "Getting ready…" : "Use as webcam"}</button>
          )}
          <button className="primary" onClick={props.onWatch}>Watch</button>
        </div>
      )}
      {incoming && camera.webcam && (
        <div className="line">
          <span className="grow" role="status">Choose <b>{camera.webcam_name}</b> as the camera in Zoom, Meet or another program.</span>
          <button disabled={busy} onClick={() => void use(false)}>Stop webcam</button>
        </div>
      )}
      {incoming && missing && (
        <div className="line">
          <span className="grow" role="status">This takes OBS, a free program that is not part of NEXUS. Install it, press Start Virtual Camera in it once and allow that in System Settings. Then quit OBS and try again.</span>
          <button onClick={() => setMissing(false)}>Close</button>
          <button className="primary" onClick={() => void api.cameraObsPage().catch((reason) => setError(String(reason)))}>Open its page</button>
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
          <span className="grow" role="status">Camera for {nameOf(note.peer)}: {note.text}.</span>
          <button onClick={() => setSeen(text!)}>Close</button>
        </div>
      )}
    </section>
  );
}

/** What of this computer can be shared. */
export type Shareable = { cameras: Named[]; mics: Named[] };

/** Which camera or microphone of this computer the other one gets. */
export function ShareChoice(props: { all: Shareable; name: string; onChoose: (kind: "camera" | "mic", id: string) => void; onClose: () => void }) {
  const { cameras, mics } = props.all;
  const [clean, setClean] = useState(readClean);
  return (
    <Modal title={`What should ${props.name} get?`} onClose={props.onClose}>
      <div className="choices">
        {cameras.map((camera) => (
          <button key={camera.id} onClick={() => props.onChoose("camera", camera.id)}>
            {camera.name}
          </button>
        ))}
        {mics.map((mic) => (
          <button key={mic.id} onClick={() => props.onChoose("mic", mic.id)}>
            {mics.length === 1 ? "Microphone" : /mic/i.test(mic.name) ? mic.name : `${mic.name} (microphone)`}
          </button>
        ))}
        {!cameras.length && !mics.length && <p>This computer has no camera or microphone that is free.</p>}
      </div>
      {mics.length > 0 && (
        <Switch
          label="Reduce noise"
          hint="Takes a fan or hiss out of the microphone"
          on={clean}
          onChange={(on) => {
            setClean(on);
            writeClean(on);
          }}
        />
      )}
    </Modal>
  );
}

/** The camera of the other computer, in the whole window. */
export function CameraView(props: { name: string; onClose: () => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [shown, setShown] = useState(false);
  const [error, setError] = useState<string>();
  const latest = useRef(props);
  latest.current = props;

  useEffect(() => {
    if (!canvas.current) return;
    let current = true;
    const player = new Player(canvas.current, () => current && setShown(true), (reason) => current && setError(reason));
    const resized = new ResizeObserver(() => canvas.current && place(canvas.current));
    resized.observe(canvas.current.parentElement!);
    void api.cameraWatch(async (picture) => {
      if (current) await player.add(picture);
      return current;
    }).then(() => current && latest.current.onClose(), (reason) => current && setError(String(reason)));
    return () => {
      current = false;
      resized.disconnect();
      player.close();
    };
  }, []);

  return (
    <div className="viewer" role="dialog" aria-label={`Camera of ${props.name}`}>
      <header data-tauri-drag-region>
        <strong className="grow" data-tauri-drag-region>Camera of {props.name}</strong>
        <button onClick={props.onClose}>Close</button>
      </header>
      <div className="view">
        <canvas ref={canvas} className={shown ? undefined : "unseen"} aria-label={`Camera of ${props.name}`} />
        {(!shown || error) && (
          <div className="wait" role="status">
            <h2>{error ? "The camera can’t be shown" : "Waiting for the camera"}</h2>
            <p>{error ?? "This takes a moment."}</p>
          </div>
        )}
      </div>
    </div>
  );
}
