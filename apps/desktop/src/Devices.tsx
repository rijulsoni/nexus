import { useCallback, useState } from "react";
import { api, type Camera, type Clip, type Control, type Label, type Link, type Mic, type Nearby, type Permission, type Same, type Place, type Status, placeOf, isLow, keepConnected, keepListening, readClean } from "./api";
import { Browse } from "./Browse";
import { ShareChoice, type Shareable } from "./Camera";
import { ControlPermission } from "./ControlDialogs";
import { CopiesDialog } from "./Copies";
import { DeviceDialog } from "./DeviceDialog";
import type { PairTarget } from "./PairDialog";
import { CopyButton, ErrorNote, Fingerprint, Icon, Laptop, Modal, Switch, Thumb } from "./ui";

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
  links: Record<string, Link>;
  control?: Control;
  clip?: Clip;
  camera?: Camera;
  mic?: Mic;
  refreshLinks: () => Promise<void>;
  onLabel: (fingerprint: string, label: Label) => void;
  onIdentity: (create: boolean) => void;
  onPair: (target: PairTarget) => void;
  onView: (fingerprint: string) => void;
  onTalk: (fingerprint: string) => void;
  same: Same[];
  refresh: () => Promise<void>;
};

const NO_LABEL: Label = { name: "", address: "" };
const sentence = (text: string) => text[0].toUpperCase() + text.slice(1).replace(/\.$/, "") + ".";

function linkName(link?: Link) {
  switch (link?.kind) {
    case "connected":
      return "Connected";
    case "connecting":
      return "Connecting…";
    case "waiting":
      return "Reconnecting…";
    default:
      return "Not connected";
  }
}

function Charge({ link }: { link?: Link }) {
  const battery = link?.kind === "connected" && link.battery;
  if (!battery) return null;
  return (
    <span className={isLow(battery) ? "bad" : "muted"}>
      {` · Battery ${battery.percent}%`}
      {battery.plugged && ", plugged in"}
    </span>
  );
}

export function Devices(props: Props) {
  const { status, identity, peers, labels, links, clip } = props;
  const [picked, setPicked] = useState<string>();
  const [open, setOpen] = useState<string>();
  const [showCode, setShowCode] = useState(false);
  const [busy, setBusy] = useState(false);
  const [copies, setCopies] = useState(false);
  const [error, setError] = useState<string>();
  const canPair = identity.kind === "ready";
  const code = identity.kind === "ready" ? identity.fingerprint : undefined;

  // Without a choice, show whichever computer is connected.
  const focus =
    peers.find((peer) => peer === picked) ??
    peers.find((peer) => links[peer]?.kind === "connected") ??
    peers[0];

  const names = (list: string[]) =>
    list.map((peer) => labels[peer]?.name || "the unnamed computer").join(", ");
  function clipHint() {
    if (!clip?.on) return "Copy here, paste on your other computer";
    const connected = peers.filter((peer) => links[peer]?.kind === "connected");
    const waiting = connected.filter((peer) => !clip.partners.includes(peer));
    if (connected.length === 0) return "Starts when a computer connects";
    return waiting.length > 0
      ? `Turn it on at ${names(waiting)} too`
      : `Shared with ${names(connected)}`;
  }

  async function change(action: () => Promise<void>) {
    setBusy(true);
    setError(undefined);
    try {
      await action();
    } catch (reason) {
      setError(sentence(String(reason)));
    }
    await props.refresh();
    setBusy(false);
  }

  return (
    <>
      <header className="page-head">
        <h1>Devices</h1>
        {peers.length > 0 && (
          <button disabled={!canPair} onClick={() => props.onPair(NO_LABEL)}>
            <Icon name="plus" /> Pair a computer
          </button>
        )}
      </header>

      <Stage {...props} focus={focus} code={code} onOpen={() => setOpen(focus)} />

      <div className="columns">
        <section className="card">
          <h2>Computers</h2>
          {peers.map((peer) => (
            <div className={peer === focus ? "device current" : "device"} key={peer}>
              <button className="pick" onClick={() => setPicked(peer)}>
                <Thumb fingerprint={peer} />
                <span className="stack">
                  <strong>{labels[peer]?.name || "Unnamed computer"}</strong>
                  <small className={links[peer]?.kind === "connected" ? "good" : undefined}>
                    {linkName(links[peer])}
                    <Charge link={links[peer]} />
                  </small>
                </span>
              </button>
              <button
                className="round"
                aria-label={`Details for ${labels[peer]?.name || "unnamed computer"}`}
                onClick={() => setOpen(peer)}
              >
                <Icon name="more" />
              </button>
            </div>
          ))}
          <NearbyList canPair={canPair} onPair={props.onPair} />
        </section>

        <section className="card">
          <h2>This computer</h2>
          <Switch
            label="Visible nearby"
            hint="Others on this network can find it"
            on={status.visible}
            disabled={busy}
            onChange={(on) => void change(() => api.setVisible(on))}
          />
          <Switch
            label="Accept connections"
            hint={peers.length === 0 ? "Pair a computer first" : "From paired computers only"}
            on={status.sessionPort !== null}
            disabled={busy || (peers.length === 0 && status.sessionPort === null)}
            onChange={(on) =>
              void change(async () => {
                await api.setListening(on);
                keepListening(on);
              })
            }
          />
          {clip?.supported && (
            <Switch
              label="Share clipboard"
              hint={clipHint()}
              on={clip.on}
              disabled={busy}
              onChange={(on) =>
                void change(async () => {
                  await api.clipSet(on);
                  await props.refreshLinks();
                })
              }
            />
          )}
          {clip?.keeping && (
            <div className="line">
              <span className="stack">
                <strong>Copied texts</strong>
                <small>The last 20 from this computer</small>
              </span>
              <button onClick={() => setCopies(true)}>Show</button>
            </div>
          )}
          {clip?.on && clip.blocked && (
            <div className="line fix" role="status">
              <small>
                Copies can arrive, but macOS won’t let NEXUS send what you copy. In settings,
                find NEXUS and always allow it.
              </small>
              <button onClick={() => void change(api.openPasteSettings)}>Open settings</button>
            </div>
          )}
          <ErrorNote>{error}</ErrorNote>
          {code && (
            <div className="line">
              <span className="stack">
                <strong>Pairing code</strong>
                <small className="mono">
                  {code.slice(0, 4)} … {code.slice(-4)}
                </small>
              </span>
              <button onClick={() => setShowCode(true)}>Show</button>
            </div>
          )}
        </section>
      </div>

      {copies && <CopiesDialog blocked={Boolean(clip?.blocked)} onClose={() => setCopies(false)} />}
      {open && peers.includes(open) && (
        <DeviceDialog
          fingerprint={open}
          label={labels[open] ?? NO_LABEL}
          controllable={Boolean(props.control?.supported)}
          connected={links[open]?.kind === "connected"}
          same={props.same.find((one) => one.peer === open)}
          refresh={props.refreshLinks}
          onLabel={(label) => props.onLabel(open, label)}
          onClose={() => setOpen(undefined)}
          onRevoke={async () => {
            await api.revoke(open);
            keepConnected(open, false);
            setOpen(undefined);
            await props.refresh();
          }}
        />
      )}
      {showCode && code && (
        <Modal title="This computer’s pairing code" onClose={() => setShowCode(false)}>
          <p className="muted">
            It identifies this computer and is safe to share. The private key stays in
            this computer’s password store.
          </p>
          <div className="code">
            <Fingerprint value={code} />
          </div>
          <footer>
            <CopyButton className="primary" value={code} label="Copy code" />
          </footer>
        </Modal>
      )}
    </>
  );
}

/** Both computers and the link between them. */
const OPPOSITE: Record<Place, Place> = { left: "right", right: "left", above: "below", below: "above" };
const EDGE: Record<Place, string> = { left: "left", right: "right", above: "top", below: "bottom" };

/** The desk from the front, with this computer in the middle. */
function Placing(props: { name: string; place: Place; onChoose: (place: Place) => void; onClose: () => void }) {
  return (
    <Modal title={`Where is ${props.name}?`} onClose={props.onClose}>
      <div className="desk">
        {(["above", "left", "right", "below"] as const).map((place) => (
          <button key={place} className={place} aria-pressed={place === props.place} onClick={() => props.onChoose(place)}>
            {place[0].toUpperCase() + place.slice(1)}
          </button>
        ))}
        <span>This computer</span>
      </div>
    </Modal>
  );
}

function Stage(props: Props & { focus?: string; code?: string; onOpen: () => void }) {
  const { status, identity, labels, focus, control, refreshLinks } = props;
  const [error, setError] = useState<string>();
  const [permission, setPermission] = useState<{ peer: string; missing: Permission }>();
  const label = (focus && props.labels[focus]) || NO_LABEL;
  const link = focus ? props.links[focus] : undefined;
  const place = placeOf(label);
  const [placing, setPlacing] = useState(false);
  const active = link !== undefined && link.kind !== "ended";
  const live = link?.kind === "connected";
  // Only the computer that opened a session can close it.
  const incoming = link?.kind === "connected" && link.rtt === null;

  async function toggle() {
    if (!focus) return;
    if (!active && !label.address.trim()) return props.onOpen();
    setError(undefined);
    try {
      await (active ? api.disconnect(focus) : api.connect(label.address, focus));
      keepConnected(focus, !active);
    } catch (reason) {
      setError(String(reason));
    }
    await props.refreshLinks();
  }

  const [woken, setWoken] = useState<string>();
  async function wake() {
    if (!focus || !label.cards) return;
    setError(undefined);
    try {
      await api.wake(label.cards);
      setWoken(focus);
      setTimeout(() => setWoken(undefined), 60_000);
      if (!active && label.address.trim()) {
        await api.connect(label.address, focus);
        keepConnected(focus, true);
      }
    } catch (reason) {
      setError(String(reason));
    }
    await props.refreshLinks();
  }

  const target = permission?.peer ?? focus ?? "";
  const ask = useCallback(
    async (prompt: boolean) => {
      const missing = await api.controlStart(target, placeOf(labels[target]), prompt);
      await refreshLinks();
      return missing;
    },
    [target, labels, refreshLinks],
  );
  async function takeControl() {
    setError(undefined);
    try {
      const missing = await ask(false);
      if (missing) setPermission({ peer: target, missing });
    } catch (reason) {
      setError(String(reason));
    }
  }

  const [sharing, setSharing] = useState<Shareable>();
  const [browsing, setBrowsing] = useState(false);
  async function sendFiles() {
    setError(undefined);
    try {
      await api.filesSend(target);
    } catch (reason) {
      setError(String(reason));
    }
    await refreshLinks();
  }

  const camera = props.camera?.supported && !props.camera.outgoing;
  const mic = props.mic?.supported && !props.mic.outgoing;
  async function choose() {
    setError(undefined);
    try {
      const [cameras, mics] = await Promise.all([camera ? api.cameraList() : [], mic ? api.micList() : []]);
      setSharing({ cameras, mics });
    } catch (reason) {
      setError(String(reason));
    }
  }
  async function share(kind: "camera" | "mic", id: string) {
    setError(undefined);
    setSharing(undefined);
    try {
      await (kind === "mic" ? api.micStart(target, id, readClean()) : api.cameraStart(target, id));
    } catch (reason) {
      setError(String(reason));
    }
    await refreshLinks();
  }

  const other = label.name || "the other computer";
  const version = link?.kind === "connected" ? link.version : undefined;
  // Control and the screen would only be refused.
  const apart = version === "older" || version === "newer";
  const update =
    version === "older"
      ? `${sentence(other).slice(0, -1)} has an older NEXUS. Quit it there and install the new version to use Control and View screen.`
      : version === "newer"
        ? `This computer has an older NEXUS than ${other}. Quit it here and install the new version to use Control and View screen.`
        : version === "silent"
          ? `${sentence(other).slice(0, -1)} has an older NEXUS. Update it if something does not work.`
          : undefined;
  const outgoing = control?.outgoing?.peer === focus ? control?.outgoing : undefined;
  const note = control?.note?.peer === focus ? control?.note : undefined;
  let title: string;
  let detail: string;
  let action = null;
  if (identity.kind === "loading") {
    title = "Opening your identity";
    detail = "Your system may ask for permission.";
  } else if (identity.kind === "none") {
    title = "Set up this computer";
    detail = "Create an identity so your other computers can recognize it.";
    action = (
      <button className="primary" onClick={() => props.onIdentity(true)}>
        Create identity
      </button>
    );
  } else if (identity.kind === "error") {
    title = "Couldn’t open your identity";
    detail = sentence(identity.message);
    action = (
      <button className="primary" onClick={() => props.onIdentity(false)}>
        Try again
      </button>
    );
  } else if (!focus) {
    title = "Add your other computer";
    detail = "Pair once, and the two can connect whenever they’re on the same network.";
    action = (
      <button className="primary" onClick={() => props.onPair(NO_LABEL)}>
        Pair a computer
      </button>
    );
  } else if (outgoing?.driving) {
    title = `You are using ${other}`;
    detail = `Push the pointer past its ${EDGE[OPPOSITE[place]]} edge to come back, or press ${
      status.platform.startsWith("windows")
        ? "Control + Alt + Esc"
        : "Control + Option + Esc"
    } to end.`;
  } else if (outgoing?.granted) {
    title = `${sentence(other).slice(0, -1)} is ready`;
    detail = `Hold the pointer at the ${EDGE[place]} edge of this screen to go there.`;
    action = (
      <button className="quiet" onClick={() => void api.controlLeave().then(refreshLinks)}>
        End
      </button>
    );
  } else if (outgoing) {
    title = `Asking ${other}`;
    detail = "Press Allow there. The question stays open for a minute.";
    action = (
      <button className="quiet" onClick={() => void api.controlLeave().then(refreshLinks)}>
        Cancel
      </button>
    );
  } else {
    title = linkName(link);
    detail = error
      ? sentence(error)
      : woken === focus && !live && link?.kind !== "ended"
        ? "Asked it to wake up. This can take a minute."
      : link?.kind === "waiting"
        ? `${sentence(link.reason)} Trying again within ${Math.max(1, Math.ceil(link.retry))} s.`
        : link?.kind === "ended"
          ? sentence(link.reason)
          : live && apart
            ? update!
          : live && note
            ? sentence(note.text)
          : update
            ? update
          : incoming
            ? "The other computer opened this connection."
            : link?.kind === "connected" && link.rtt !== null
              ? `${link.rtt.toFixed(2)} ms round trip`
              : link?.kind === "connecting"
                ? `Trying ${label.address}.`
                : label.address
                  ? "Both computers need NEXUS open."
                  : "Add its address to connect from here.";
    action = (
      <>
        {!live && focus && Boolean(label.cards?.length) && (
          <button className="quiet" disabled={woken === focus} title="Works in the same network, if that computer may be woken by the network" onClick={() => void wake()}>
            Wake
          </button>
        )}
        {!incoming && (
          <button className={active ? "quiet" : "primary"} onClick={() => void toggle()}>
            {active ? "Disconnect" : label.address.trim() ? "Connect" : "Add address"}
          </button>
        )}
        {live && control?.supported && !control.outgoing && !control.hosted && (
          <>
            <button className="quiet" title="Get files from there, or send some. Drop a folder on this window to send it" onClick={() => setBrowsing(true)}>
              Files
            </button>
            <button className="quiet" title="Write to whoever is there, or send a link" onClick={() => props.onTalk(focus)}>
              Message
            </button>
            {(camera || mic) && (
              <button className="quiet" onClick={() => void choose()}>
                Camera or mic
              </button>
            )}
            {!apart && (
              <>
                <button className="quiet" onClick={() => props.onView(focus)}>
                  View screen
                </button>
                <button className="primary" onClick={() => void takeControl()}>
                  Control
                </button>
              </>
            )}
          </>
        )}
      </>
    );
  }

  const moving = live || link?.kind === "connecting";
  return (
    <>
      {sharing && (
        <ShareChoice all={sharing} name={other} onChoose={(kind, id) => void share(kind, id)} onClose={() => setSharing(undefined)} />
      )}
      {browsing && focus && live && (
        <Browse key={focus} peer={focus} name={other} onSend={() => void sendFiles()} onClose={() => setBrowsing(false)} />
      )}
      {placing && focus && (
        <Placing
          name={other}
          place={place}
          onChoose={(place) => {
            props.onLabel(focus, { ...label, place, onLeft: undefined });
            setPlacing(false);
          }}
          onClose={() => setPlacing(false)}
        />
      )}
    <section className={live ? "stage live" : "stage"} aria-label="Connection">
      <div className={`duo ${place}`}>
        <figure>
          <Laptop fingerprint={props.code} />
          <figcaption>
            <strong>{status.name}</strong>
            <small>{status.ip ?? "No network"}</small>
          </figcaption>
        </figure>
        <div className="between">
          <span className={moving ? "flow moving" : "flow"} />
          {focus && !control?.outgoing && (
            <button
              className="round"
              title="Where it stands on your desk"
              aria-label={`Where ${other} stands`}
              onClick={() => setPlacing(true)}
            >
              <Icon name="swap" />
            </button>
          )}
        </div>
        <figure>
          {focus ? (
            <Laptop fingerprint={focus} dim={!live} />
          ) : (
            <Laptop dim>
              <Icon name="plus" />
            </Laptop>
          )}
          <figcaption>
            <strong>{focus ? label.name || "Unnamed computer" : "Your other computer"}</strong>
            <small>{focus ? label.address || "No address yet" : "Not paired yet"}</small>
          </figcaption>
        </figure>
      </div>
      <div className="stage-foot">
        <div role="status">
          <h2>{title}</h2>
          <p>{detail}</p>
        </div>
        {action}
      </div>
    </section>
      {permission && (
        <ControlPermission
          permission={permission.missing}
          retry={ask}
          onClose={() => setPermission(undefined)}
        />
      )}
    </>
  );
}

function NearbyList(props: { canPair: boolean; onPair: (target: PairTarget) => void }) {
  const [nearby, setNearby] = useState<Nearby[]>();
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string>();

  async function search() {
    setSearching(true);
    setError(undefined);
    try {
      setNearby(await api.discover());
    } catch (reason) {
      setError(`Couldn’t search: ${reason}`);
    }
    setSearching(false);
  }

  return (
    <>
      {!searching &&
        nearby?.map((device) => (
          <div className="device" key={device.name}>
            <Thumb />
            <span className="stack grow">
              <strong>{device.name}</strong>
              <small>Nearby at {device.address}</small>
            </span>
            <button disabled={!props.canPair} onClick={() => props.onPair(device)}>
              Pair
            </button>
          </div>
        ))}
      {!searching && nearby?.length === 0 && (
        <p className="muted pad">
          Nothing found. On the other computer, open NEXUS and turn on “Visible nearby”.
        </p>
      )}
      <ErrorNote>{error}</ErrorNote>
      <button className="search" disabled={searching} onClick={() => void search()}>
        <Icon name="search" />
        {searching ? "Searching for five seconds…" : "Find computers nearby"}
      </button>
    </>
  );
}
