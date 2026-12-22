import { useCallback, useEffect, useState } from "react";
import { api, isPreview, readLabels, writeLabels, type Label, type Status, type Timing } from "./api";
import { Devices, type IdentityState } from "./Devices";
import { PairDialog, type PairTarget } from "./PairDialog";
import { ErrorNote } from "./ui";

const PAGES = ["Devices", "Diagnostics", "Settings"] as const;
type Page = (typeof PAGES)[number];

export function App() {
  const [page, setPage] = useState<Page>("Devices");
  const [status, setStatus] = useState<Status>();
  const [peers, setPeers] = useState<string[]>([]);
  const [identity, setIdentity] = useState<IdentityState>({ kind: "loading" });
  const [labels, setLabels] = useState(readLabels);
  const [pairing, setPairing] = useState<PairTarget>();
  const [error, setError] = useState<string>();

  const refresh = useCallback(async () => {
    try {
      const [nextStatus, nextPeers] = await Promise.all([api.status(), api.peers()]);
      setStatus(nextStatus);
      setPeers(nextPeers);
      setError(undefined);
    } catch (reason) {
      setError(`Couldn’t read this computer’s state: ${reason}`);
    }
  }, []);

  const loadIdentity = useCallback(async (create: boolean) => {
    setIdentity({ kind: "loading" });
    try {
      const fingerprint = await api.identity(create);
      setIdentity(fingerprint ? { kind: "ready", fingerprint } : { kind: "none" });
    } catch (reason) {
      setIdentity({ kind: "error", message: String(reason) });
    }
  }, []);

  useEffect(() => {
    void refresh();
    void loadIdentity(false);
  }, [refresh, loadIdentity]);

  function saveLabel(fingerprint: string, label: Label) {
    const next = { ...labels, [fingerprint]: label };
    setLabels(next);
    writeLabels(next);
  }

  async function paired(fingerprint: string, name: string, address: string) {
    const known = labels[fingerprint];
    saveLabel(fingerprint, {
      name: name || known?.name || "",
      address: address || known?.address || "",
    });
    setPairing(undefined);
    // A running listener only knows the peers it started with.
    if (status?.sessionPort) {
      await api
        .setListening(false)
        .then(() => api.setListening(true))
        .catch((reason) => setError(`Connection tests are off: ${reason}`));
    }
    await refresh();
  }

  return (
    <div className="app">
      <nav aria-label="Main">
        <div className="brand">NEXUS</div>
        {PAGES.map((item) => (
          <button
            key={item}
            aria-current={page === item ? "page" : undefined}
            onClick={() => setPage(item)}
          >
            {item}
          </button>
        ))}
        <p>
          Early build. It pairs computers and tests the link. Keyboard and mouse sharing isn’t
          ready yet.
        </p>
        {isPreview && <p className="preview">Sample data</p>}
      </nav>
      <main>
        <ErrorNote>{error}</ErrorNote>
        {status && page === "Devices" && (
          <Devices
            status={status}
            identity={identity}
            peers={peers}
            labels={labels}
            onLabel={saveLabel}
            onIdentity={(create) => void loadIdentity(create)}
            onPair={setPairing}
            refresh={refresh}
          />
        )}
        {status && page === "Diagnostics" && <Diagnostics status={status} refresh={refresh} />}
        {status && page === "Settings" && <Settings status={status} refresh={refresh} />}
      </main>
      {pairing && identity.kind === "ready" && (
        <PairDialog
          mine={identity.fingerprint}
          ip={status?.ip ?? null}
          target={pairing}
          onClose={() => setPairing(undefined)}
          onPaired={(...result) => void paired(...result)}
        />
      )}
    </div>
  );
}

function Diagnostics({ status, refresh }: { status: Status; refresh: () => Promise<void> }) {
  const [running, setRunning] = useState(false);
  const [timing, setTiming] = useState<Timing>();
  const [error, setError] = useState<string>();

  async function run() {
    setRunning(true);
    setError(undefined);
    setTiming(undefined);
    try {
      setTiming(await api.loopback());
    } catch (reason) {
      setError(`The self-test failed: ${reason}`);
    }
    setRunning(false);
  }

  return (
    <>
      <header className="page-head">
        <h1>Diagnostics</h1>
      </header>
      <section>
        <div className="row">
          <h2>Self-test</h2>
          <button disabled={running} onClick={() => void run()}>
            {running ? "Running…" : "Run self-test"}
          </button>
        </div>
        <p className="muted">
          Sends 100 encrypted round trips inside this computer. It doesn’t measure your network.
        </p>
        <ErrorNote>{error}</ErrorNote>
        {timing && (
          <dl className="numbers" role="status">
            <div>
              <dt>Median</dt>
              <dd>{timing.p50.toFixed(3)} ms</dd>
            </div>
            <div>
              <dt>95th percentile</dt>
              <dd>{timing.p95.toFixed(3)} ms</dd>
            </div>
            <div>
              <dt>Round trips</dt>
              <dd>{timing.samples}</dd>
            </div>
          </dl>
        )}
      </section>
      <section>
        <div className="row">
          <h2>System permissions</h2>
          <button onClick={() => void refresh()}>Check again</button>
        </div>
        <p className="muted">Nothing in this build uses these. They’ll matter for input sharing.</p>
        <ul className="list">
          {status.permissions.map(([name, value]) => (
            <li key={name} className="row">
              <span>{name}</span>
              <span className={value === "granted" ? "good" : "muted"}>
                {value[0].toUpperCase() + value.slice(1)}
              </span>
            </li>
          ))}
        </ul>
      </section>
      <section>
        <h2>System</h2>
        <p className="mono">{status.platform}</p>
      </section>
    </>
  );
}

function Settings({ status, refresh }: { status: Status; refresh: () => Promise<void> }) {
  const [name, setName] = useState(status.name);
  const [message, setMessage] = useState<string>();
  const [error, setError] = useState<string>();

  async function save() {
    setMessage(undefined);
    setError(undefined);
    try {
      await api.setName(name);
      // Restart the advertisement so nearby computers see the new name.
      if (status.visible) await api.setVisible(true);
      setMessage("Saved");
    } catch (reason) {
      setError(String(reason));
    }
    await refresh();
  }

  return (
    <>
      <header className="page-head">
        <h1>Settings</h1>
      </header>
      <form
        className="narrow"
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <label className="field">
          This computer’s name
          <input
            value={name}
            maxLength={64}
            onChange={(event) => {
              setName(event.target.value);
              setMessage(undefined);
            }}
          />
          <small>Others on the network see this while the computer is visible.</small>
        </label>
        <ErrorNote>{error}</ErrorNote>
        <div className="actions">
          <button className="primary" disabled={!name.trim() || name.trim() === status.name}>
            Save name
          </button>
          <span role="status" className="good">
            {message}
          </span>
        </div>
      </form>
    </>
  );
}
