import { useCallback, useId, useState } from "react";
import { api, type Camera, type Clip, type Control, type Label, type Link, type Mic, type Nearby, type Permission, type Same, type Place, type Status, placeOf, isLow, keepConnected, keepListening, readClean } from "./api";
import { Browse } from "./Browse";
import { ShareChoice, type Shareable } from "./Camera";
import { ControlPermission } from "./ControlDialogs";
import { CopiesDialog } from "./Copies";
import { DeviceDialog } from "./DeviceDialog";
import { Lately } from "./History";
import type { PairTarget } from "./PairDialog";
import { PowerLine } from "./PowerLine";
import { SameLine } from "./SameFolder";
import { colours, CopyButton, Desk, ErrorNote, Fingerprint, Icon, Modal, Switch, Thumb, type IconName } from "./ui";
import { Unattended } from "./Unattended";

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
  /** The computer whose page is open. */
  focus?: string;
  refresh: () => Promise<void>;
};

const NO_LABEL: Label = { name: "", address: "" };
const sentence = (text: string) => text[0].toUpperCase() + text.slice(1).replace(/\.$/, "") + ".";

export function linkName(link?: Link) {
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
    <p className={isLow(battery) ? "low" : undefined}>
      Battery {battery.percent}%{battery.plugged && ", plugged in"}
    </p>
  );
}

/** The page of one computer, or what to do before there is one. */
export function Devices(props: Props) {
  const { kind } = props.identity;
  if (!props.focus || kind === "none" || kind === "error") return <AddPage {...props} />;
  return <Computer {...props} focus={props.focus} />;
}

/** How other computers find this one, and which may come in. */
export function ThisComputer(props: Pick<Props, "status" | "identity" | "peers" | "refresh">) {
  const { status, identity, peers } = props;
  const [showCode, setShowCode] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const code = identity.kind === "ready" ? identity.fingerprint : undefined;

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
      <ErrorNote>{error}</ErrorNote>
      <div className="line">
        <strong>Address</strong>
        <span className="muted">{status.ip ?? "No network"}</span>
      </div>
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
      {showCode && code && (
        <Modal title="This computer’s pairing code" onClose={() => setShowCode(false)}>
          <p className="muted">
            It identifies this computer and is safe to share. The private key stays in this computer’s password store.
          </p>
          <div className="code">
            <Fingerprint value={code} />
          </div>
          <footer>
            <CopyButton className="primary" value={code} label="Copy code" />
          </footer>
        </Modal>
      )}
    </section>
  );
}

/** What is copied here can be pasted on every connected computer. */
export function Copying(props: Pick<Props, "clip" | "peers" | "links" | "labels" | "refreshLinks">) {
  const { clip, peers, links, labels } = props;
  const [copies, setCopies] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  if (!clip) return null;

  const names = (list: string[]) => list.map((peer) => labels[peer]?.name || "the unnamed computer").join(", ");
  function hint() {
    if (!clip?.on) return "Copy here, paste on your other computer";
    const connected = peers.filter((peer) => links[peer]?.kind === "connected");
    const waiting = connected.filter((peer) => !clip.partners.includes(peer));
    if (connected.length === 0) return "Starts when a computer connects";
    return waiting.length > 0 ? `Turn it on at ${names(waiting)} too` : `Shared with ${names(connected)}`;
  }
  async function change(action: () => Promise<void>) {
    setBusy(true);
    setError(undefined);
    await action().catch((reason) => setError(sentence(String(reason))));
    await props.refreshLinks();
    setBusy(false);
  }

  return (
    <>
      {clip.supported && (
        <Switch label="Copy and paste" hint={hint()} on={clip.on} disabled={busy} onChange={(on) => void change(() => api.clipSet(on))} />
      )}
      {clip.on && clip.blocked && (
        <div className="line fix" role="status">
          <small>
            Copies can arrive, but macOS won’t let NEXUS send what you copy. In settings, find NEXUS and always allow it.
          </small>
          <button onClick={() => void change(api.openPasteSettings)}>Open settings</button>
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
      {clip.keeping && (
        <div className="line">
          <span className="stack">
            <strong>Copied texts</strong>
            <small>The last 20 from this computer</small>
          </span>
          <button onClick={() => setCopies(true)}>Show</button>
        </div>
      )}
      {copies && <CopiesDialog blocked={Boolean(clip.blocked)} onClose={() => setCopies(false)} />}
    </>
  );
}

/** How a computer gets into the list. */
export function AddPage(props: Props) {
  const { identity } = props;
  const canPair = identity.kind === "ready";
  const [title, detail] =
    identity.kind === "loading"
      ? ["Opening your identity", "Your system may ask for permission."]
      : identity.kind === "none"
        ? ["Set up this computer", "Create an identity so your other computers can recognize it."]
        : identity.kind === "error"
          ? ["Couldn’t open your identity", sentence(identity.message)]
          : ["Add a computer", "Pair once, and the two can connect whenever they’re on the same network."];
  return (
    <>
      <section className="hero add" aria-label="Add a computer">
        <div className="hero-text">
          <h1>{title}</h1>
          <p role="status">{detail}</p>
          <div className="hero-actions">
            {identity.kind === "ready" && (
              <button className="primary" onClick={() => props.onPair(NO_LABEL)}>
                <Icon name="plus" /> Pair a computer
              </button>
            )}
            {(identity.kind === "none" || identity.kind === "error") && (
              <button className="primary" onClick={() => props.onIdentity(identity.kind === "none")}>
                {identity.kind === "none" ? "Create identity" : "Try again"}
              </button>
            )}
          </div>
        </div>
        <Desk on={false} />
      </section>
      <div className="columns">
        <section className="card">
          <h2>Nearby</h2>
          <NearbyList canPair={canPair} onPair={props.onPair} />
        </section>
        <ThisComputer {...props} />
      </div>
    </>
  );
}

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

/** Something to do with a computer that is connected. */
function Act(props: { label: string; about: string; icon: IconName; disabled: boolean; onClick: () => void }) {
  const id = useId();
  return (
    <button className="act" aria-labelledby={id} aria-describedby={`${id}-about`} disabled={props.disabled} onClick={props.onClick}>
      <Icon name={props.icon} />
      <strong id={id}>{props.label}</strong>
      <small id={`${id}-about`}>{props.about}</small>
    </button>
  );
}

function Computer(props: Props & { focus: string }) {
  const { status, labels, focus, control, refreshLinks } = props;
  const [open, setOpen] = useState(false);
  const [power, setPower] = useState(false);
  const [error, setError] = useState<string>();
  const [permission, setPermission] = useState<{ peer: string; missing: Permission }>();
  const label = labels[focus] ?? NO_LABEL;
  const link = props.links[focus];
  const place = placeOf(label);
  const [placing, setPlacing] = useState(false);
  const active = link !== undefined && link.kind !== "ended";
  const live = link?.kind === "connected";
  // Only the computer that opened a session can close it.
  const incoming = link?.kind === "connected" && link.rtt === null;

  async function toggle() {
    if (!active && !label.address.trim()) return setOpen(true);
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
    if (!label.cards) return;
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

  const target = permission?.peer ?? focus;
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
      ? `${sentence(other).slice(0, -1)} has an older NEXUS. Quit it there and install the new version to see its screen and use your keyboard there.`
      : version === "newer"
        ? `This computer has an older NEXUS than ${other}. Quit it here and install the new version to see that screen and use your keyboard there.`
        : version === "silent"
          ? `${sentence(other).slice(0, -1)} has an older NEXUS. Update it if something does not work.`
          : undefined;
  const outgoing = control?.outgoing?.peer === focus ? control?.outgoing : undefined;
  const note = control?.note?.peer === focus ? control?.note : undefined;
  let title: string;
  let detail: string;
  let action = null;
  if (props.identity.kind === "loading") {
    title = "Opening your identity";
    detail = "Your system may ask for permission.";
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
      <button className="primary" onClick={() => void api.controlLeave().then(refreshLinks)}>
        End
      </button>
    );
  } else if (outgoing) {
    title = `Asking ${other}`;
    detail = "Press Allow there. The question stays open for a minute.";
    action = (
      <button className="primary" onClick={() => void api.controlLeave().then(refreshLinks)}>
        Cancel
      </button>
    );
  } else {
    title =
      link?.kind === "connected" && link.rtt !== null
        ? `Connected, ${link.rtt < 1 ? "less than 1" : Math.round(link.rtt)} ms away`
        : linkName(link);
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
            : live
              ? ""
              : link?.kind === "connecting"
                ? `Trying ${label.address}.`
                : label.address
                  ? "Both computers need NEXUS open."
                  : "Add its address to connect from here.";
    const usable = live && control?.supported && !control.hosted && !apart;
    action = (
      <>
        {usable && (
          <>
            <button className="primary" onClick={() => props.onView(focus)}>
              <Icon name="screen" /> Open its screen
            </button>
            <button className="deep" onClick={() => void takeControl()}>
              <Icon name="mouse" /> Use my keyboard there
            </button>
          </>
        )}
        {!incoming && !active && (
          <button className="primary" onClick={() => void toggle()}>
            {label.address.trim() ? "Connect" : "Add address"}
          </button>
        )}
        {!live && Boolean(label.cards?.length) && (
          <button
            className="deep"
            disabled={woken === focus}
            title="Works in the same network, if that computer may be woken by the network"
            onClick={() => void wake()}
          >
            Wake
          </button>
        )}
      </>
    );
  }

  if (browsing && live) {
    return <Browse key={focus} peer={focus} name={other} onSend={() => void sendFiles()} onClose={() => setBrowsing(false)} />;
  }
  const idle = !live || Boolean(control?.outgoing) || Boolean(control?.hosted);
  return (
    <>
      <section className="hero" style={colours(focus)} aria-label="Connection">
        <div className="hero-text">
          <h1>{label.name || "Unnamed computer"}</h1>
          <div role="status">
            <p className="state">{title}</p>
            {detail && <p>{detail}</p>}
          </div>
          <Charge link={link} />
          <div className="hero-actions">{action}</div>
        </div>
        <Desk on={live} />
        <div className="corner">
          {!incoming && active && !outgoing && (
            <button className="quiet" onClick={() => void toggle()}>
              Disconnect
            </button>
          )}
          {control?.supported && !control.outgoing && (
            <button className="square" title="Where it stands on your desk" aria-label={`Where ${other} stands`} onClick={() => setPlacing(true)}>
              <Icon name="swap" />
            </button>
          )}
          <button
            className="square"
            title="Name, address and details"
            aria-label={`Details for ${label.name || "unnamed computer"}`}
            onClick={() => setOpen(true)}
          >
            <Icon name="more" />
          </button>
        </div>
      </section>

      {control?.supported && (
        <div className="acts">
          <Act label="Files" about="Get, send and look" icon="folder" disabled={idle} onClick={() => setBrowsing(true)} />
          <Act label="Message" about="Write to whoever is there" icon="chat" disabled={idle} onClick={() => props.onTalk(focus)} />
          {(props.camera?.supported || props.mic?.supported) && (
            <Act label="Camera and mic" about="Lend the ones from here" icon="camera" disabled={idle || !(camera || mic)} onClick={() => void choose()} />
          )}
          <Act label="Power" about="Lock, sleep or restart" icon="power" disabled={!live} onClick={() => setPower(true)} />
        </div>
      )}

      <div className="columns">
        <section>
          <h2>Shared</h2>
          <Copying {...props} />
          {control?.supported && (
            <>
              <SameLine key={`same ${focus}`} peer={focus} name={other} same={props.same.find((one) => one.peer === focus)} refresh={refreshLinks} />
              <Unattended key={focus} peer={focus} name={sentence(other).slice(0, -1)} />
            </>
          )}
        </section>
        <Lately peer={focus} />
      </div>

      {open && (
        <DeviceDialog
          fingerprint={focus}
          label={label}
          controllable={Boolean(control?.supported)}
          connected={live}
          onLabel={(label) => props.onLabel(focus, label)}
          onClose={() => setOpen(false)}
          onRevoke={async () => {
            await api.revoke(focus);
            keepConnected(focus, false);
            setOpen(false);
            await props.refresh();
          }}
        />
      )}
      {power && live && (
        <Modal title="Lock, sleep or restart" onClose={() => setPower(false)}>
          <PowerLine peer={focus} name={other} />
        </Modal>
      )}
      {sharing && (
        <ShareChoice all={sharing} name={other} onChoose={(kind, id) => void share(kind, id)} onClose={() => setSharing(undefined)} />
      )}
      {placing && (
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
      {permission && (
        <ControlPermission permission={permission.missing} retry={ask} onClose={() => setPermission(undefined)} />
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
