import { useCallback, useEffect, useState } from "react";
import { api, type Label, type Permission, type Same, type Timing } from "./api";
import { HealthLine } from "./Health";
import { ControlPermission } from "./ControlDialogs";
import { PowerLine } from "./PowerLine";
import { ProgramsLine } from "./Programs";
import { SameLine } from "./SameFolder";
import { SpeedTest } from "./SpeedTest";
import { ErrorNote, Fingerprint, Modal, Switch } from "./ui";

export function DeviceDialog(props: {
  fingerprint: string;
  label: Label;
  onLabel: (label: Label) => void;
  /** This system can be controlled. */
  controllable: boolean;
  connected: boolean;
  same?: Same;
  refresh: () => Promise<void>;
  onRevoke: () => Promise<void>;
  onClose: () => void;
}) {
  const { fingerprint, label } = props;
  const [confirming, setConfirming] = useState(false);
  const [measuring, setMeasuring] = useState(false);
  const [timing, setTiming] = useState<Timing>();
  const [error, setError] = useState<string>();
  const [unattended, setUnattended] = useState<boolean>();
  const [asking, setAsking] = useState(false);
  const [permission, setPermission] = useState<Permission>();

  const look = useCallback(async () => {
    setUnattended((await api.unattended()).includes(fingerprint));
  }, [fingerprint]);
  useEffect(() => {
    look().catch((reason) => setError(String(reason)));
  }, [look]);

  const turnOn = useCallback(
    async (prompt: boolean) => {
      const missing = await api.unattendedSet(fingerprint, true, prompt);
      await look();
      return missing;
    },
    [fingerprint, look],
  );
  async function setAlways(on: boolean) {
    setError(undefined);
    setAsking(false);
    try {
      if (on) setPermission((await turnOn(false)) ?? undefined);
      else await api.unattendedSet(fingerprint, false, false);
      await look();
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function measure() {
    setMeasuring(true);
    setTiming(undefined);
    setError(undefined);
    try {
      setTiming(await api.ping(label.address, fingerprint));
    } catch (reason) {
      setError(
        `Couldn’t measure: ${reason}. Check the address, and that the other computer accepts connections.`,
      );
    }
    setMeasuring(false);
  }

  async function remove() {
    try {
      await props.onRevoke();
    } catch (reason) {
      setError(`Couldn’t remove: ${reason}`);
      setConfirming(false);
    }
  }

  if (permission) {
    return (
      <ControlPermission permission={permission} retry={turnOn} onClose={() => setPermission(undefined)} />
    );
  }
  return (
    <Modal title={label.name || "Unnamed computer"} onClose={props.onClose}>
      <div className="pair-fields">
        <label className="field">
          Name
          <input
            value={label.name}
            maxLength={64}
            onChange={(event) => props.onLabel({ ...label, name: event.target.value })}
          />
        </label>
        <label className="field">
          Address
          <input
            value={label.address}
            placeholder="192.168.1.20"
            spellCheck={false}
            onChange={(event) => props.onLabel({ ...label, address: event.target.value })}
          />
        </label>
      </div>
      {props.controllable && props.connected && <HealthLine peer={fingerprint} />}
      {props.controllable && props.connected && <ProgramsLine peer={fingerprint} name={label.name || "that computer"} />}
      {props.controllable && props.connected ? <SpeedTest peer={fingerprint} /> : <div className="line">
        <span className="stack">
          <strong>Connection speed</strong>
          <small role="status">
            {timing
              ? `${timing.samples} round trips: median ${timing.p50.toFixed(2)} ms, 95th percentile ${timing.p95.toFixed(2)} ms`
              : "Sends 100 small messages and times them"}
          </small>
        </span>
        <button disabled={measuring || !label.address.trim()} onClick={() => void measure()}>
          {measuring ? "Measuring…" : "Measure"}
        </button>
      </div>}
      {props.controllable && props.connected && (
        <PowerLine peer={fingerprint} name={label.name || "that computer"} />
      )}
      {props.controllable && (
        <SameLine peer={fingerprint} name={label.name || "that computer"} same={props.same} refresh={props.refresh} />
      )}
      {props.controllable && (
        <Switch
          label="It may use this computer without asking"
          hint="For when nobody is here to press Allow"
          on={Boolean(unattended) || asking}
          disabled={unattended === undefined}
          onChange={(on) => (on ? setAsking(true) : void setAlways(false))}
        />
      )}
      {asking && (
        <div className="line fix" role="alert">
          <small>
            {label.name || "That computer"} can then see, control and restart this one and get its files at any time. This
            computer stays awake and unlocked, so anyone near it can use it too.
          </small>
          <button onClick={() => setAsking(false)}>Cancel</button>
          <button className="primary" onClick={() => void setAlways(true)}>
            Turn on
          </button>
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
      <div className="code">
        <Fingerprint value={fingerprint} />
      </div>
      <footer>
        {confirming ? (
          <>
            <span className="grow">You’ll need to pair again to reconnect.</span>
            <button onClick={() => setConfirming(false)}>Keep</button>
            <button className="danger" onClick={() => void remove()}>
              Remove
            </button>
          </>
        ) : (
          <>
            <button className="danger" onClick={() => setConfirming(true)}>
              Remove computer…
            </button>
            <span className="grow" />
            <button className="primary" onClick={props.onClose}>
              Done
            </button>
          </>
        )}
      </footer>
    </Modal>
  );
}
