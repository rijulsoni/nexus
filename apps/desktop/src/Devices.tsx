import { useState } from "react";
import { api, compact, type Label, type Nearby, type Status, type Timing } from "./api";
import type { PairTarget } from "./PairDialog";
import { CopyButton, ErrorNote, Fingerprint, Switch } from "./ui";

export type IdentityState =
  | { kind: "loading" }
  | { kind: "none" }
  | { kind: "ready"; fingerprint: string }
  | { kind: "error"; message: string };

type Props = {
  status: Status;
  identity: IdentityState;
  peers: string[];
  labels: Record<string, Label>;
  onLabel: (fingerprint: string, label: Label) => void;
  onIdentity: (create: boolean) => void;
  onPair: (target: PairTarget) => void;
  refresh: () => Promise<void>;
};

export function Devices(props: Props) {
  const { status, identity, peers, labels } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [nearby, setNearby] = useState<Nearby[]>();
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string>();
  const canPair = identity.kind === "ready";

  async function change(action: () => Promise<void>) {
    setBusy(true);
    setError(undefined);
    try {
      await action();
    } catch (reason) {
      setError(String(reason));
    }
    await props.refresh();
    setBusy(false);
  }

  async function search() {
    setSearching(true);
    setSearchError(undefined);
    try {
      setNearby(await api.discover());
    } catch (reason) {
      setSearchError(`Couldn’t search: ${reason}`);
    }
    setSearching(false);
  }

  return (
    <>
      <header className="page-head">
        <h1>Devices</h1>
        <button
          className="primary"
          disabled={!canPair}
          onClick={() => props.onPair({ name: "", address: "" })}
        >
          Pair a computer
        </button>
      </header>

      <section className="desk" aria-label="Your computers">
        <div className="screen this">
          <div className="glass">
            <strong>{status.name}</strong>
            <span>{status.ip ?? "No network"}</span>
          </div>
          <small>This computer</small>
        </div>
        {peers.map((peer) => (
          <div className="screen" key={peer}>
            <div className="glass">
              <strong>{labels[peer]?.name || "Unnamed computer"}</strong>
              <span>{labels[peer]?.address || "No address saved"}</span>
            </div>
            <small>Trusted</small>
          </div>
        ))}
        {peers.length === 0 && (
          <div className="screen vacant">
            <div className="glass">
              <span>Your other computer goes here once it’s paired</span>
            </div>
          </div>
        )}
      </section>

      <div className="columns">
        <div>
          <section>
            <h2>Trusted computers</h2>
            {peers.length === 0 ? (
              <p className="muted">None yet. Pair one to test the connection to it.</p>
            ) : (
              <ul className="list">
                {peers.map((peer) => (
                  <Peer
                    key={peer}
                    fingerprint={peer}
                    label={labels[peer] ?? { name: "", address: "" }}
                    onLabel={(label) => props.onLabel(peer, label)}
                    onRevoke={async () => {
                      await api.revoke(peer);
                      await props.refresh();
                    }}
                  />
                ))}
              </ul>
            )}
          </section>
          <section>
            <div className="row">
              <h2>On this network</h2>
              <button disabled={searching} onClick={() => void search()}>
                {searching ? "Searching…" : "Search"}
              </button>
            </div>
            <ErrorNote>{searchError}</ErrorNote>
            {searching && <div className="progress" />}
            {!searching && nearby?.length === 0 && (
              <p className="muted">
                Nothing found. Turn on “Visible on this network” on the other computer, or pair
                using its address.
              </p>
            )}
            {!searching && nearby && nearby.length > 0 && (
              <ul className="list">
                {nearby.map((device) => (
                  <li key={device.name} className="row">
                    <span className="stack">
                      <strong>{device.name}</strong>
                      <small>{device.address}, not verified</small>
                    </span>
                    <button disabled={!canPair} onClick={() => props.onPair(device)}>
                      Pair
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {!nearby && !searching && !searchError && (
              <p className="muted">Look for computers with NEXUS open. Takes five seconds.</p>
            )}
          </section>
        </div>

        <aside>
          <section>
            <h2>This computer</h2>
            <Switch
              label="Visible on this network"
              hint="Shares its name so others can find it"
              on={status.visible}
              disabled={busy}
              onChange={(on) => void change(() => api.setVisible(on))}
            />
            <Switch
              label="Accept connection tests"
              hint={
                peers.length === 0
                  ? "Pair a computer first"
                  : status.sessionPort
                    ? `Trusted computers only, UDP port ${status.sessionPort}`
                    : "From trusted computers only"
              }
              on={status.sessionPort !== null}
              disabled={busy || (peers.length === 0 && status.sessionPort === null)}
              onChange={(on) => void change(() => api.setListening(on))}
            />
            <ErrorNote>{error}</ErrorNote>
          </section>
          <section>
            <div className="row">
              <h2>Fingerprint</h2>
              {identity.kind === "ready" && (
                <CopyButton value={identity.fingerprint} label="Copy" />
              )}
            </div>
            {identity.kind === "loading" && (
              <p className="muted">Reading the Keychain. macOS may ask for permission.</p>
            )}
            {identity.kind === "none" && (
              <>
                <p className="muted">
                  Create an identity so other computers can recognize this one. The private key
                  stays in your Keychain.
                </p>
                <button className="primary" onClick={() => props.onIdentity(true)}>
                  Create identity
                </button>
              </>
            )}
            {identity.kind === "ready" && <Fingerprint value={identity.fingerprint} />}
            {identity.kind === "error" && (
              <>
                <ErrorNote>{`Couldn’t read the identity: ${identity.message}`}</ErrorNote>
                <button onClick={() => props.onIdentity(false)}>Try again</button>
              </>
            )}
          </section>
        </aside>
      </div>
    </>
  );
}

function Peer(props: {
  fingerprint: string;
  label: Label;
  onLabel: (label: Label) => void;
  onRevoke: () => Promise<void>;
}) {
  const { fingerprint, label } = props;
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [testing, setTesting] = useState(false);
  const [timing, setTiming] = useState<Timing>();
  const [error, setError] = useState<string>();

  async function test() {
    setTesting(true);
    setTiming(undefined);
    setError(undefined);
    try {
      setTiming(await api.ping(label.address, fingerprint));
    } catch (reason) {
      setError(
        `Couldn’t connect: ${reason}. Check the address, and that the other computer accepts connection tests.`,
      );
    }
    setTesting(false);
  }

  async function remove() {
    try {
      await props.onRevoke();
    } catch (reason) {
      setError(`Couldn’t remove: ${reason}`);
      setConfirming(false);
    }
  }

  return (
    <li>
      <div className="row">
        <span className="stack">
          <strong>{label.name || "Unnamed computer"}</strong>
          <small className="mono">
            {compact(fingerprint).slice(0, 4)} … {compact(fingerprint).slice(-4)}
          </small>
        </span>
        <span className="actions">
          <button aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Hide details" : "Details"}
          </button>
          <button
            disabled={testing || !label.address.trim()}
            title={label.address.trim() ? undefined : "Add its address in Details first"}
            onClick={() => void test()}
          >
            {testing ? "Testing…" : "Test connection"}
          </button>
        </span>
      </div>
      {timing && (
        <p className="result" role="status">
          Connected. {timing.samples} round trips: median {timing.p50.toFixed(2)} ms, 95th
          percentile {timing.p95.toFixed(2)} ms.
        </p>
      )}
      <ErrorNote>{error}</ErrorNote>
      {open && (
        <div className="details">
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
          <Fingerprint value={fingerprint} />
          {confirming ? (
            <div className="row">
              <span>Remove trust? You’ll need to pair again.</span>
              <span className="actions">
                <button onClick={() => setConfirming(false)}>Keep</button>
                <button className="danger" onClick={() => void remove()}>
                  Remove trust
                </button>
              </span>
            </div>
          ) : (
            <button className="danger" onClick={() => setConfirming(true)}>
              Remove trust…
            </button>
          )}
        </div>
      )}
    </li>
  );
}
