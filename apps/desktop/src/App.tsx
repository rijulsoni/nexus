import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, IDLE, isPreview, keepConnected, keepListening, KEYS, readLabels, readStart, readViewed, writeLabels, writeViewed, type Camera, type Clip, type Control, type Files, type Label, type Later, type Link, type Message, type Mic, type Phone, type Prefs, type Same, type Status, type Timing } from "./api";
import { CameraBar, CameraView } from "./Camera";
import { ControlQuestion, Hosted } from "./ControlDialogs";
import { FilesBar, FilesQuestion } from "./FileTransfers";
import { AddPage, Copying, Devices, linkName, ThisComputer, type IdentityState } from "./Devices";
import { HistoryPage } from "./History";
import { MicBar } from "./Mic";
import { PairDialog, type PairTarget } from "./PairDialog";
import { LaterBar, PowerLine } from "./PowerLine";
import { PhonePage } from "./PhonePage";
import { SameBar } from "./SameFolder";
import { TalkBar, TalkDialog } from "./Talk";
import { Viewer } from "./Viewer";
import { readTheme, THEMES, writeTheme, type Theme } from "./theme";
import { ErrorNote, Icon, Switch, Thumb, type IconName } from "./ui";
import { checkUpdates, isDue, keepUpdates, known, readUpdates, RELEASES } from "./updates";

const PAGES = { Phone: "phone", History: "history", Settings: "settings" } as const;
/** "Devices" is the page of the computer that is chosen on the left. */
type Page = keyof typeof PAGES | "Devices" | "Add" | "Diagnostics";

export function App() {
  const [page, setPage] = useState<Page>("Devices");
  const [status, setStatus] = useState<Status>();
  const [peers, setPeers] = useState<string[]>([]);
  const [identity, setIdentity] = useState<IdentityState>({ kind: "loading" });
  const [labels, setLabels] = useState(readLabels);
  const [links, setLinks] = useState<Record<string, Link>>({});
  const [phone, setPhone] = useState<Phone>({ kind: "off" });
  const [control, setControl] = useState<Control>();
  const [clip, setClip] = useState<Clip>();
  const [files, setFiles] = useState<Files>();
  const [camera, setCamera] = useState<Camera>();
  const [mic, setMic] = useState<Mic>();
  const [news, setNews] = useState<Message | null>();
  /** The last message that someone here saw or closed. */
  const [seen, setSeen] = useState(0);
  const [talking, setTalking] = useState<string>();
  const [same, setSame] = useState<Same[]>([]);
  const [later, setLater] = useState<Later[]>([]);
  const [watching, setWatching] = useState<string>();
  const [viewing, setViewing] = useState<string>();
  const [pairing, setPairing] = useState<PairTarget>();
  const [picked, setPicked] = useState<string>();
  /** Choosing a computer always leads to the beginning of its page. */
  const [visit, setVisit] = useState(0);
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

  const refreshLinks = useCallback(async () => {
    try {
      const [nextLinks, nextPhone, nextControl, nextClip, nextFiles, nextCamera, nextMic, nextNews, nextSame, nextLater] = await Promise.all([
        api.links(),
        api.phoneStatus(),
        api.controlStatus(),
        api.clipStatus(),
        api.filesStatus(),
        api.cameraStatus(),
        api.micStatus(),
        api.talkNews(),
        api.sameStatus(),
        api.laterStatus(),
      ]);
      setNews(nextNews);
      setSame(nextSame);
      setLater(nextLater);
      setFiles(nextFiles);
      setCamera(nextCamera);
      setMic(nextMic);
      setClip(nextClip);
      setControl(nextControl);
      setLinks(nextLinks);
      // "Off" must not hide the permission step, which only the page knows about.
      setPhone((now) =>
        now.kind === "needsPermission" && nextPhone.kind === "off" ? now : nextPhone,
      );
    } catch (reason) {
      setError(`Couldn’t read connections: ${reason}`);
    }
  }, []);

  useEffect(() => {
    void refreshLinks();
    const timer = setInterval(() => void refreshLinks(), 1000);
    return () => clearInterval(timer);
  }, [refreshLinks]);

  useEffect(() => {
    const names = Object.entries(labels).map(([peer, label]) => [peer, label.name]);
    void api.setNames(Object.fromEntries(names)).catch(() => {});
  }, [labels]);

  // Goes on where it was before NEXUS was closed. Whoever pressed Disconnect stays disconnected.
  const begun = useRef(false);
  useEffect(() => {
    if (begun.current || !status || identity.kind !== "ready") return;
    begun.current = true;
    void (async () => {
      const { listening, connect } = readStart();
      try {
        if (listening && peers.length > 0 && !status.sessionPort) {
          await api.setListening(true);
          await refresh();
        }
        // Those that are there already belong to a page that was loaded again.
        const open = await api.links();
        for (const peer of connect) {
          const address = labels[peer]?.address.trim();
          if (peers.includes(peer) && address && !open[peer]) await api.connect(address, peer);
        }
      } catch (reason) {
        setError(`Couldn’t connect as before: ${reason}`);
      }
      await refreshLinks();
    })();
  }, [status, identity, peers, labels, refresh, refreshLinks]);

  function saveLabel(fingerprint: string, label: Label) {
    const next = { ...labels, [fingerprint]: label };
    setLabels(next);
    writeLabels(next);
  }

  // What a connection teaches about the other computer: a new address, and how to wake it.
  useEffect(() => {
    const next = { ...labels };
    for (const [peer, link] of Object.entries(links)) {
      if (link.kind !== "connected") continue;
      const label = next[peer] ?? { name: "", address: "" };
      const { moved, cards } = link;
      if (moved && label.address === moved.from) next[peer] = { ...label, address: moved.to };
      if (cards?.length && String(cards) !== String(label.cards)) next[peer] = { ...(next[peer] ?? label), cards };
    }
    if (Object.keys(next).some((peer) => next[peer] !== labels[peer])) {
      setLabels(next);
      writeLabels(next);
    }
  }, [links, labels]);

  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (panel.current) panel.current.scrollTop = 0;
  }, [page, visit]);
  function pick(peer: string) {
    setPicked(peer);
    setPage("Devices");
    setVisit((now) => now + 1);
  }
  // Without a choice, show whichever computer is connected.
  const focus =
    peers.find((peer) => peer === picked) ?? peers.find((peer) => links[peer]?.kind === "connected") ?? peers[0];

  async function paired(fingerprint: string, name: string, address: string, called: boolean) {
    const known = labels[fingerprint];
    saveLabel(fingerprint, {
      ...known,
      name: known?.name || name,
      address: address || known?.address || "",
    });
    setPairing(undefined);
    pick(fingerprint);
    // Both sides accept from now on, so that either can reach the other. This also starts a
    // running listener again, which only knows the peers it started with.
    try {
      await api.setListening(true);
      keepListening(true);
    } catch (reason) {
      setError(`This computer doesn’t accept connections: ${reason}`);
    }
    await refresh();
    if (!called) return;
    // The other computer does the same at this moment. It refuses until it is done.
    await new Promise((done) => setTimeout(done, 1500));
    try {
      await api.connect(address, fingerprint);
      keepConnected(fingerprint, true);
    } catch (reason) {
      setError(`Paired, but couldn’t connect: ${reason}`);
    }
    await refreshLinks();
  }

  // Whoever has the messages in front of them has seen the last one.
  useEffect(() => {
    if (news && news.peer === talking) setSeen(news.id);
  }, [news, talking]);
  const unseen = news && news.id > seen ? news : undefined;

  // Only for whoever turned it on, and once a day.
  const mine = status?.version;
  const [update, setUpdate] = useState<string>();
  useEffect(() => {
    if (!mine) return;
    const look = () => {
      setUpdate(readUpdates().on ? known(mine) : undefined);
      if (isDue()) void checkUpdates(mine).then(setUpdate, () => {});
    };
    look();
    const timer = setInterval(look, 60 * 60_000);
    return () => clearInterval(timer);
  }, [mine]);

  function view(peer: string) {
    writeViewed(peer);
    setViewing(peer);
  }
  // The keys that work from anywhere. The window is in front by now.
  useEffect(
    () =>
      api.onShortcut(() => {
        if (viewing) return;
        const usable = (peer: string | null): peer is string => {
          const link = peer ? links[peer] : undefined;
          return link?.kind === "connected" && link.version !== "older" && link.version !== "newer";
        };
        const last = readViewed();
        const peer = usable(last) ? last : peers.find(usable);
        setPage("Devices");
        if (peer) view(peer);
        else setError("No computer is connected, so there is no screen to open.");
      }),
    [viewing, links, peers],
  );

  const shared = (status: Status) => ({
    status,
    identity,
    peers,
    labels,
    links,
    control,
    clip,
    camera,
    mic,
    same,
    focus,
    refresh,
    refreshLinks,
    onTalk: setTalking,
    onView: view,
    onLabel: saveLabel,
    onIdentity: (create: boolean) => void loadIdentity(create),
    onPair: setPairing,
  });
  const nameOf = (peer: string) => labels[peer]?.name || "an unnamed computer";

  return (
    <div className="app">
      <div className="drag" data-tauri-drag-region />
      <nav aria-label="Main">
        <div className="brand">nexus</div>
        <div className="peers">
          {peers.map((peer) => (
            <button key={peer} className="pick" aria-current={page === "Devices" && peer === focus ? "page" : undefined} onClick={() => pick(peer)}>
              <Thumb fingerprint={peer} />
              <span className="stack">
                <strong>{labels[peer]?.name || "Unnamed computer"}</strong>
                <small className={links[peer]?.kind === "connected" ? "good" : undefined}>{linkName(links[peer])}</small>
              </span>
            </button>
          ))}
          <button aria-current={page === "Add" || (page === "Devices" && !focus) ? "page" : undefined} onClick={() => setPage("Add")}>
            <Icon name="plus" />
            Add a computer
          </button>
        </div>
        <div className="nav-foot">
          {phone.kind === "on" && phone.phone && (
            <button className="controlled" onClick={() => setPage("Phone")}>
              <i /> {phone.phone} is in control{phone.watching && " and sees your screen"}
            </button>
          )}
          {update && (
            <button className="controlled" title="Opens its page on GitHub" onClick={() => void api.talkOpen(RELEASES).catch((reason) => setError(String(reason)))}>
              <i /> NEXUS {update} is out
            </button>
          )}
          {isPreview && <p>Preview with sample data</p>}
        </div>
        {(Object.entries(PAGES) as [keyof typeof PAGES, IconName][]).map(([item, icon]) => (
          <button
            key={item}
            aria-current={page === item || (item === "Settings" && page === "Diagnostics") ? "page" : undefined}
            onClick={() => setPage(item)}
          >
            <Icon name={icon} />
            {item}
          </button>
        ))}
      </nav>
      <main>
      <div className={`panel ${page.toLowerCase()}`} ref={panel}>
        {control?.hosted && (
          <Hosted key={control.hosted} control={control} name={nameOf(control.hosted)} refresh={refreshLinks} />
        )}
        <ErrorNote>{error}</ErrorNote>
        <CameraBar
          camera={camera}
          nameOf={nameOf}
          onWatch={() => setWatching(camera?.incoming ?? undefined)}
          refresh={refreshLinks}
        />
        <MicBar mic={mic} nameOf={nameOf} refresh={refreshLinks} />
        <TalkBar news={news} seen={seen} nameOf={nameOf} onReply={setTalking} onClose={() => setSeen(news?.id ?? 0)} />
        <SameBar all={same} nameOf={nameOf} refresh={refreshLinks} />
        <LaterBar all={later} nameOf={nameOf} refresh={refreshLinks} />
        <FilesBar files={files} nameOf={nameOf} refresh={refreshLinks} />
        {status && page === "Devices" && <Devices key={visit} {...shared(status)} />}
        {status && page === "Add" && <AddPage {...shared(status)} />}
        {status && page === "Phone" && <PhonePage phone={phone} setPhone={setPhone} />}
        {page === "History" && <HistoryPage labels={labels} />}
        {status && page === "Diagnostics" && <Diagnostics status={status} refresh={refresh} onBack={() => setPage("Settings")} />}
        {status && page === "Settings" && (
          <Settings status={status} refresh={refresh} onUpdate={setUpdate} onCheck={() => setPage("Diagnostics")}>
            <ThisComputer {...shared(status)} />
            {clip && (
              <section className="card">
                <h2>Copying</h2>
                <Copying {...shared(status)} />
              </section>
            )}
          </Settings>
        )}
      </div>
      </main>
      {files?.asked && !control?.asked && (
        <FilesQuestion
          key={files.asked.id}
          asked={files.asked}
          name={nameOf(files.asked.peer)}
          onAnswered={() => void refreshLinks()}
        />
      )}
      {control?.asked && (
        <ControlQuestion
          key={control.asked.id}
          id={control.asked.id}
          screen={control.asked.screen}
          name={nameOf(control.asked.peer)}
          onAnswered={() => void refreshLinks()}
        />
      )}
      {watching && !viewing && (
        <CameraView
          name={nameOf(watching)}
          onClose={() => {
            setWatching(undefined);
            void refreshLinks();
          }}
        />
      )}
      {viewing && (
        <Viewer
          key={viewing}
          peer={viewing}
          name={nameOf(viewing)}
          system={links[viewing]?.kind === "connected" ? links[viewing].system : undefined}
          battery={links[viewing]?.kind === "connected" ? links[viewing].battery : undefined}
          news={unseen && nameOf(unseen.peer)}
          onTalk={() => setTalking(unseen?.peer ?? viewing)}
          windows={status?.platform.startsWith("windows") ?? false}
          onClose={() => {
            setViewing(undefined);
            void refreshLinks();
          }}
        />
      )}
      {talking && (
        <TalkDialog
          // Not the same as that of the viewer, which stands next to it.
          key={`talk ${talking}`}
          peer={talking}
          name={nameOf(talking)}
          connected={links[talking]?.kind === "connected"}
          onClose={() => setTalking(undefined)}
        />
      )}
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

function Diagnostics({ status, refresh, onBack }: { status: Status; refresh: () => Promise<void>; onBack: () => void }) {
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
        <button className="square" aria-label="Back" onClick={onBack}>
          <Icon name="back" />
        </button>
        <h1 className="grow">Diagnostics</h1>
      </header>
      <section className="card">
        <div className="line">
          <span className="stack">
            <h2>Self-test</h2>
            <small>100 encrypted round trips inside this computer. Your network isn’t used.</small>
          </span>
          <button className="primary" disabled={running} onClick={() => void run()}>
            {running ? "Running…" : "Run self-test"}
          </button>
        </div>
        <ErrorNote>{error}</ErrorNote>
        {timing && (
          <dl className="numbers" role="status">
            <div>
              <dt>Median</dt>
              <dd>
                {timing.p50.toFixed(3)} <small>ms</small>
              </dd>
            </div>
            <div>
              <dt>95th percentile</dt>
              <dd>
                {timing.p95.toFixed(3)} <small>ms</small>
              </dd>
            </div>
            <div>
              <dt>Round trips</dt>
              <dd>{timing.samples}</dd>
            </div>
          </dl>
        )}
      </section>
      <section className="card">
        <div className="line">
          <span className="stack">
            <h2>System permissions</h2>
            <small>“Input posting” lets your phone and other computers control this one. The others aren’t used yet.</small>
          </span>
          <button onClick={() => void refresh()}>Check again</button>
        </div>
        {status.permissions.map(([name, value]) => (
          <div key={name} className="line">
            <span>{name}</span>
            <span className={value === "granted" ? "good" : "muted"}>
              {value[0].toUpperCase() + value.slice(1)}
            </span>
          </div>
        ))}
        <div className="line">
          <span>System</span>
          <span className="muted">{status.platform}</span>
        </div>
      </section>
    </>
  );
}

/** What a PC needs before it can have an extra display. Nothing on other computers. */
function DisplayDriver() {
  const [ready, setReady] = useState<boolean | null>(null);
  const [error, setError] = useState<string>();
  useEffect(() => {
    const look = () => void api.displayDriver().then(setReady, () => {});
    look();
    const timer = setInterval(look, 3000);
    return () => clearInterval(timer);
  }, []);
  if (ready === null) return null;
  return (
    <section className="card">
      <h2>Extra display</h2>
      {ready ? (
        <>
          <p className="good" role="status">
            Ready. Open this PC’s screen on another computer and press Extra display there.
          </p>
          <p className="muted">
            If the new display is always on, select it in the display settings of Windows and choose Disconnect this
            display. NEXUS turns it on when it is needed.
          </p>
        </>
      ) : (
        <>
          <p className="muted">
            Another computer can be one more monitor for this PC. That takes the free Virtual Display Driver, which is
            not part of NEXUS.
          </p>
          <ol className="how">
            <li>Download Virtual Driver Control from its page and open it.</li>
            <li>Under Display driver lifecycle, press Download &amp; install and allow it.</li>
          </ol>
          <div className="actions">
            <button onClick={() => void api.openDisplayDriver().catch((reason) => setError(String(reason)))}>
              Open its page
            </button>
          </div>
          <ErrorNote>{error}</ErrorNote>
        </>
      )}
    </section>
  );
}

/** Whether to ask GitHub for a newer NEXUS. */
function Updates({ version, onUpdate }: { version: string; onUpdate: (version?: string) => void }) {
  const [on, setOn] = useState(() => readUpdates().on);
  const [busy, setBusy] = useState(false);
  const [told, setTold] = useState<string>();
  const [error, setError] = useState<string>();
  async function check() {
    setBusy(true);
    setTold(undefined);
    setError(undefined);
    try {
      const found = await checkUpdates(version);
      onUpdate(found);
      setTold(found ? `NEXUS ${found} is out` : "No newer version is out");
    } catch (reason) {
      setError(`Couldn’t ask GitHub: ${reason instanceof Error ? reason.message : reason}`);
    }
    setBusy(false);
  }
  return (
    <>
      <Switch
        label="Look for new versions"
        hint="Asks GitHub once a day. Nothing else here uses the internet by itself"
        on={on}
        onChange={(next) => {
          keepUpdates(next);
          setOn(next);
          if (next) void check();
          else onUpdate(undefined);
        }}
      />
      <div className="line">
        <span className="stack">
          <strong>NEXUS {version}</strong>
          <small role="status">{told ?? "Check now asks GitHub this once"}</small>
        </span>
        <button disabled={busy} onClick={() => void check()}>{busy ? "Checking…" : "Check now"}</button>
      </div>
      <ErrorNote>{error}</ErrorNote>
    </>
  );
}

function Settings(props: {
  status: Status;
  refresh: () => Promise<void>;
  onUpdate: (version?: string) => void;
  onCheck: () => void;
  children: ReactNode;
}) {
  const { status, refresh, onUpdate } = props;
  const [theme, setTheme] = useState(readTheme);
  const [name, setName] = useState(status.name);
  const [itself, setItself] = useState<boolean>();
  const [startError, setStartError] = useState<string>();
  useEffect(() => {
    api.opensItself().then(setItself, () => {});
  }, []);
  async function openItself(on: boolean) {
    setStartError(undefined);
    await api.setOpensItself(on).catch((reason) => setStartError(String(reason)));
    setItself(await api.opensItself());
  }
  const [prefs, setPrefs] = useState<Prefs>();
  const [prefsError, setPrefsError] = useState<string>();
  useEffect(() => {
    api.prefs().then(setPrefs, () => {});
  }, []);
  async function choose(next: Prefs) {
    setPrefsError(undefined);
    // At once, so that the next choice builds on it.
    setPrefs(next);
    await api.setPrefs(next).catch((reason) => setPrefsError(String(reason)));
    setPrefs(await api.prefs());
  }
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
        className="card form"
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
          <small>Others see this while “Visible nearby” is on.</small>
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
      {props.children}
      <section className="card">
        <h2>How NEXUS behaves</h2>
        <Switch
          label="Open when you log in"
          hint="NEXUS then waits in the menu bar, or next to the clock on Windows"
          on={Boolean(itself)}
          disabled={itself === undefined}
          onChange={(on) => void openItself(on)}
        />
        <ErrorNote>{startError}</ErrorNote>
        <Switch
          label="Notifications"
          hint="When another device connects, sees or uses this computer, or writes to you"
          on={Boolean(prefs?.notify)}
          disabled={!prefs}
          onChange={(notify) => prefs && void choose({ ...prefs, notify })}
        />
        <label className="line">
          <span className="stack">
            <strong>End unused control</strong>
            <small>When another computer sees or uses this one, but does nothing for this long</small>
          </span>
          <select value={prefs?.idle ?? 0} disabled={!prefs} onChange={(event) => prefs && void choose({ ...prefs, idle: Number(event.target.value) })}>
            {IDLE.map((minutes) => (
              <option key={minutes} value={minutes}>
                {minutes === 0 ? "Never" : minutes < 60 ? `${minutes} minutes` : minutes === 60 ? "1 hour" : `${minutes / 60} hours`}
              </option>
            ))}
          </select>
        </label>
        <label className="line">
          <span className="stack">
            <strong>Open the other screen from anywhere</strong>
            <small>These keys bring up the computer whose screen you saw last, whatever is in front</small>
          </span>
          <select value={prefs?.shortcut ?? 0} disabled={!prefs} onChange={(event) => prefs && void choose({ ...prefs, shortcut: Number(event.target.value) })}>
            {KEYS.map((keys, number) => <option key={number} value={number}>{keys[status.platform.startsWith("windows") ? 1 : 0]}</option>)}
          </select>
        </label>
        <Switch
          label="Keep what you copy"
          hint="The last 20 texts, until NEXUS closes. Secrets from most password managers are left out, but not a password that you copy elsewhere"
          on={Boolean(prefs?.copies)}
          disabled={!prefs}
          onChange={(copies) => prefs && void choose({ ...prefs, copies })}
        />
        <ErrorNote>{prefsError}</ErrorNote>
        <PowerLine name="this computer" />
        <label className="line">
          <strong>Colours</strong>
          <select
            value={theme}
            onChange={(event) => {
              writeTheme(event.target.value as Theme);
              setTheme(readTheme());
            }}
          >
            {Object.entries(THEMES).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </label>
        <Updates version={status.version} onUpdate={onUpdate} />
        <div className="line">
          <span className="stack">
            <strong>Diagnostics</strong>
            <small>A self-test, and what the system lets NEXUS do</small>
          </span>
          <button onClick={props.onCheck}>Open</button>
        </div>
      </section>
      <DisplayDriver />
    </>
  );
}
