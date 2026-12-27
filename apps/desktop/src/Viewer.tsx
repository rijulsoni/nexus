import { useEffect, useRef, useState } from "react";
import { api, isLow, type Battery, EXTRA, POINTER, QUALITIES, readQuality, SOUND, writeQuality, type Files, type Passing, type Quality, type System } from "./api";
import { NOT_ALLOWED } from "./Browse";
import { count } from "./FileTransfers";
import { Recorder, screenshot } from "./recorder";
import { enlarge, ZOOMS, type Zoom, follow, FULL_SCREEN, place, Player, pointAt, press, roomIn, SHORTCUTS, Sound } from "./screen";
import { Icon } from "./ui";

/** How long a lost screen is waited for. */
const PATIENCE = 10 * 60_000;
/** How often a computer may say that it is still busy with what was before. */
const BUSY = 5;

/** The screen of another computer, used as if one sat in front of it. */
export function Viewer(props: { peer: string; name: string; system?: System | null; battery?: Battery | null; windows: boolean; /** Who wrote something that nobody here has seen. */ news?: string; onTalk: () => void; onClose: () => void }) {
  const { peer, name } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const pointer = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<"asking" | "starting" | "shown" | "lost" | "over">("asking");
  /** Counts how often it was asked for. */
  const [attempt, setAttempt] = useState(0);
  /** It was allowed once, so a lost connection is no reason to end. */
  const granted = useRef(false);
  /** Since when it is gone. Absent while it is shown. */
  const lost = useRef<number>(undefined);
  const busy = useRef(0);
  const [reason, setReason] = useState<string>();
  const [full, setFull] = useState(false);
  const [flow, setFlow] = useState("");
  const [heard, setHeard] = useState(false);
  const [muted, setMuted] = useState(false);
  const sound = useRef<Sound>(undefined);
  const [displays, setDisplays] = useState(1);
  const [extra, setExtra] = useState(false);
  /** The other computer lets this one see it, but not use it. */
  const [watching, setWatching] = useState(false);
  /** It was asked for more, and nobody there has answered yet. */
  const [wishing, setWishing] = useState(false);
  const wished = useRef(false);
  /** Copied text can be typed there, and that is going on. */
  const [letters, setLetters] = useState(false);
  const [typing, setTyping] = useState(false);
  /** Another display is shown in a window of its own. */
  const [second, setSecond] = useState(false);
  const [shown, setShown] = useState(0);
  /** Files are held over the window. */
  const [over, setOver] = useState(false);
  /** Files that were dropped here are on their way, and what became of them. */
  const [sending, setSending] = useState(false);
  const [moving, setMoving] = useState<Files["outgoing"]>(null);
  const [dropped, setDropped] = useState<string>();
  useEffect(() => {
    void api.filesAim(peer).catch(() => {});
    const stop = api.onDragged(({ over, sent, error }) => {
      setOver(over);
      if (sent) setSending(true);
      if (sent || over) setDropped(undefined);
      if (error) setDropped(error);
    });
    return () => {
      stop();
      void api.filesAim(null).catch(() => {});
    };
  }, [peer]);
  useEffect(() => {
    if (!sending) return;
    let current = true;
    const look = async () => {
      const files = await api.filesStatus().catch(() => undefined);
      if (!current || !files) return;
      setMoving(files.outgoing);
      if (files.outgoing) return;
      setSending(false);
      const { ended } = files;
      if (ended?.peer !== peer || ended.incoming) return;
      setDropped(ended.error ? `The files were not sent: ${ended.error}.` : `${name} has ${count(ended.count)}.`);
    };
    void look();
    const timer = setInterval(() => void look(), 400);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [sending, peer, name]);
  useEffect(() => {
    if (!dropped) return;
    const timer = setTimeout(() => setDropped(undefined), 10_000);
    return () => clearTimeout(timer);
  }, [dropped]);
  const [quality, setQuality] = useState(() => readQuality(peer));
  // The same, for what runs outside of drawing.
  const wanted = useRef(quality);
  const [zoom, setZoom] = useState<Zoom>(1);
  const [hint, setHint] = useState<string>();
  /** The hint is about a file that can be shown. */
  const [saved, setSaved] = useState(false);
  const [menu, setMenu] = useState(false);
  const tools = useRef<HTMLDivElement>(null);
  /** How long it has been going on, in seconds. */
  const [recorded, setRecorded] = useState<number>();
  const recorder = useRef<Recorder>(undefined);
  const [hidden, setHidden] = useState(false);
  const [hiding, setHiding] = useState(false);
  /** Hidden, or to be hidden again once the screen is back. */
  const dark = useRef(false);
  useEffect(() => {
    if (!hint) return;
    const timer = setTimeout(() => setHint(undefined), 10_000);
    return () => clearTimeout(timer);
  }, [hint]);
  function tell(text?: string, file = false) {
    setHint(text);
    setSaved(file);
  }
  useEffect(() => {
    if (!menu) return;
    const away = (event: PointerEvent) => !tools.current?.contains(event.target as Node) && setMenu(false);
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  }, [menu]);
  const recording = recorded !== undefined;
  useEffect(() => {
    if (!recording) return;
    const timer = setInterval(() => {
      if (recorder.current) setRecorded(Math.floor((Date.now() - recorder.current.since) / 1000));
    }, 500);
    return () => clearInterval(timer);
  }, [recording]);

  async function picture() {
    try {
      await screenshot(canvas.current!);
      tell("The screenshot is in Downloads.", true);
    } catch (why) {
      tell(`The screenshot was not saved: ${String(why).replace(/\.$/, "")}.`);
    }
  }
  async function record() {
    if (recorder.current) return;
    let mine: Recorder;
    try {
      mine = await Recorder.start(canvas.current!, sound.current!);
    } catch (why) {
      return tell(`It cannot record: ${String(why).replace(/\.$/, "")}.`);
    }
    recorder.current = mine;
    // It has the sound even while it is muted here.
    fit();
    setRecorded(0);
    // The screen may have ended while the file was made.
    if (ended.current) mine.stop();
    try {
      await mine.saved;
      tell("The recording is in Downloads.", true);
    } catch (why) {
      tell(`The recording broke off: ${String(why).replace(/\.$/, "")}. What came before it, if anything, is in Downloads.`);
    }
    recorder.current = undefined;
    setRecorded(undefined);
    fit();
  }
  const ended = useRef(false);
  // The same number, for what runs outside of drawing.
  const display = useRef(0);
  const quiet = () => sound.current?.needed === false;
  function fit() {
    if (!canvas.current) return;
    void api.screenRoom(roomIn(canvas.current, display.current), wanted.current, quiet()).catch(() => {});
  }
  function choose(next: Quality) {
    wanted.current = next;
    setQuality(next);
    writeQuality(peer, next);
    fit();
  }
  function magnify(next: Zoom) {
    if (!canvas.current) return;
    enlarge(canvas.current, next);
    setZoom(next);
    fit();
    canvas.current.focus();
  }
  function show(number: number) {
    display.current = number;
    setShown(number);
    fit();
    canvas.current?.focus();
  }

  /** For programs there into which nothing can be pasted. */
  async function type() {
    if (!letters) return tell(`${name} has an older version of NEXUS, so nothing can be typed there from here.`);
    tell();
    try {
      if (!(await api.screenType())) tell("It stopped before all of it was typed.");
    } catch (why) {
      tell(`Nothing was typed: ${String(why).replace(/\.$/, "")}.`);
    }
    setTyping(false);
  }

  async function wish() {
    wished.current = true;
    setWishing(true);
    canvas.current?.focus();
    await api.controlWish().catch((why) => tell(String(why)));
  }
  // The answer, or a change that nobody here asked for.
  const wasWatching = useRef(false);
  useEffect(() => {
    if (wasWatching.current && !watching) tell(`You can use ${name} now.`);
    if (!wasWatching.current && watching) tell(`${name} now lets you only watch.`);
    if (watching && display.current === EXTRA) show(0);
    wasWatching.current = watching;
  }, [watching]);
  useEffect(() => {
    if (wishing || !wished.current) return;
    wished.current = false;
    if (watching) tell(`${name} did not give you control.`);
  }, [wishing]);

  /** The display that a second window would show. Absent if there is no other. */
  const another = displays > 1 ? (shown === EXTRA ? 0 : (shown + 1) % displays) : shown === EXTRA ? 0 : extra ? EXTRA : undefined;
  const noExtra = `${name} cannot add a display yet. If it is a Windows PC, open NEXUS there and follow Settings, Extra display. Then open its screen again.`;
  async function openSecond() {
    if (another === undefined) return tell(`${name} has only one display.${watching ? "" : ` ${noExtra}`}`);
    try {
      await api.screenOpen(name, another);
    } catch (why) {
      tell(`The second window did not open: ${String(why).replace(/\.$/, "")}.`);
    }
  }

  /** Turns the screen black for whoever is there. */
  async function hide(on: boolean) {
    canvas.current?.focus();
    setHiding(true);
    try {
      await api.screenHide(peer, on);
      setHidden(on);
      dark.current = on;
      tell(on ? `The screen of ${name} is black there, and its keyboard and mouse do nothing. It shows again when you end this.` : undefined);
    } catch (why) {
      const text = String(why);
      if (on) dark.current = false;
      tell(
        text === NOT_ALLOWED
          ? `First turn on “It may use this computer without asking” for this computer, in NEXUS on ${name}.`
          : `The screen there is ${on ? "not hidden" : "still hidden"}: ${text.replace(/\.$/, "")}.`,
      );
    }
    setHiding(false);
  }

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== FULL_SCREEN || event.repeat) return;
      event.preventDefault();
      setFull((now) => !now);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    if (!full) return;
    void api.fullScreen(true).catch(() => setFull(false));
    return () => void api.fullScreen(false).catch(() => {});
  }, [full]);
  useEffect(() => {
    if (state === "over") setFull(false);
  }, [state]);

  useEffect(() => {
    if (!canvas.current) return;
    ended.current = false;
    const view = canvas.current.parentElement!;
    let current = true;
    let started = false;
    // While a window is being dragged larger, its size changes all the time.
    let settling: ReturnType<typeof setTimeout> | undefined;
    const resized = new ResizeObserver(() => {
      if (canvas.current) place(canvas.current);
      clearTimeout(settling);
      settling = setTimeout(() => started && fit(), 200);
    });
    resized.observe(view);
    let release: (() => void) | undefined;
    const over = (why?: string, passing?: Passing | null) => {
      if (!current) return;
      current = false;
      ended.current = true;
      recorder.current?.stop();
      release?.();
      setReason(why);
      setHidden(false);
      if (pointer.current) pointer.current.hidden = true;
      const again = granted.current && passing && (passing === "lost" || busy.current++ < BUSY);
      if (again) lost.current ??= Date.now();
      setState(again ? "lost" : "over");
    };
    const player = new Player(
      canvas.current,
      () => {
        recorder.current?.shown();
        if (!current || release || !canvas.current) return;
        setState("shown");
        lost.current = undefined;
        busy.current = 0;
        release = follow(canvas.current, () => display.current);
        if (dark.current) void hide(true);
      },
      (why) => {
        void api.controlLeave();
        over(`the picture could not be shown: ${why}`);
      },
    );
    // Later, because development mounts everything twice and only the second time counts.
    const start = setTimeout(() => {
      started = true;
      api.screenStart(peer, roomIn(canvas.current!, display.current), wanted.current, quiet(), async (picture) => {
        if (current && picture[0] === SOUND) {
          speaker.add(picture.subarray(1));
          setHeard(true);
        } else if (current && picture[0] === POINTER) {
          if (canvas.current && pointer.current) pointAt(canvas.current, pointer.current, picture.subarray(1));
        } else if (current) await player.add(picture);
        return current;
      }).catch((why) => over(String(why), "lost"));
    });
    const speaker = new Sound();
    speaker.mute(sound.current?.muted ?? false);
    sound.current = speaker;
    let before = { at: performance.now(), shown: 0 };
    const timer = setInterval(() => {
      if (!started) return;
      const now = performance.now();
      if (now - before.at > 2000) {
        const rate = Math.round(((player.shown - before.shown) * 1000) / (now - before.at));
        setFlow(`${rate} pictures a second, ${canvas.current?.width} × ${canvas.current?.height}. ${player.received} received, ${player.shown} shown, decoded ${player.kind}.`);
        before = { at: now, shown: player.shown };
      }
      void api.controlStatus().then(({ outgoing, note }) => {
        if (outgoing?.peer === peer && outgoing.screen) {
          setDisplays(outgoing.displays ?? 1);
          setExtra(outgoing.extra ?? false);
          // How it begins is no news.
          if (!granted.current) wasWatching.current = outgoing.watching ?? false;
          setWatching(outgoing.watching ?? false);
          setWishing(outgoing.wishing ?? false);
          setSecond(outgoing.second ?? false);
          setLetters(outgoing.letters ?? false);
          setTyping(outgoing.typing ?? false);
          if (outgoing.granted) granted.current = true;
          if (outgoing.granted) setState((now) => (now === "asking" ? "starting" : now));
        } else {
          if (note?.peer === peer) over(note.text, note.passing);
          else over();
        }
      }, () => {});
    }, 700);
    return () => {
      const going = started && current;
      current = false;
      ended.current = true;
      recorder.current?.stop();
      clearTimeout(start);
      clearTimeout(settling);
      resized.disconnect();
      clearInterval(timer);
      release?.();
      player.close();
      speaker.close();
      if (going) void api.controlLeave();
    };
  }, [peer, attempt]);

  /** Asks again. The other computer decides anew, so without its standing yes someone answers there. */
  function ask() {
    setState("asking");
    setAttempt((now) => now + 1);
  }
  useEffect(() => {
    if (state !== "lost") return;
    let waiting = true;
    const end = (why: string) => {
      setReason(why);
      setState("over");
    };
    const timer = setInterval(async () => {
      const links = await api.links().catch(() => undefined);
      if (!waiting) return;
      const link = links?.[peer];
      if (link?.kind === "connected") ask();
      else if (link?.kind === "ended") end(link.reason);
      else if (Date.now() - lost.current! > PATIENCE) end("the connection did not come back");
    }, 500);
    return () => {
      waiting = false;
      clearInterval(timer);
    };
  }, [state, peer]);

  const title = {
    asking: lost.current ? "Opening the screen again" : `Asking ${name}`,
    starting: "Waiting for the picture",
    shown: name,
    lost: "Connection lost",
    over: "Not connected to the screen",
  }[state];
  const detail = {
    asking: lost.current ? "If it asks there, someone has to press Allow." : "Press Allow there. The question stays open for a minute.",
    starting: "This takes a moment.",
    shown: "",
    lost: "The screen comes back by itself once the computers are connected again.",
    over: reason ? reason[0].toUpperCase() + reason.slice(1).replace(/\.$/, "") + "." : "It has ended.",
  }[state];

  return (
    <div className={`viewer${full ? " full" : ""}${zoom === 1 ? "" : " zoomed"}`} role="dialog" aria-label={`Screen of ${name}`}>
      <header data-tauri-drag-region>
        <strong className="grow" data-tauri-drag-region title={flow}>
          {name}
        </strong>
        {state === "shown" && watching && <span role="status">Only watching</span>}
        {state === "shown" && watching && (
          <button disabled={wishing} title="Someone there has to allow it" onClick={() => void wish()}>
            {wishing ? "Asked for control" : "Ask for control"}
          </button>
        )}
        {props.battery && isLow(props.battery) && (
          <span className="low" role="status">Battery {props.battery.percent}%</span>
        )}
        {props.news && (
          <button className="news" onClick={props.onTalk}>Message from {props.news}</button>
        )}
        {state === "shown" && zoom !== 1 && (
          <button title="Show the whole screen again" onClick={() => magnify(1)}>Zoom {zoom * 100}% ×</button>
        )}
        {state === "shown" && heard && (
          <button
            onClick={() => {
              sound.current?.mute(!muted);
              setMuted(!muted);
              fit();
              canvas.current?.focus();
            }}
          >
            <Icon name={muted ? "silent" : "sound"} />
            {muted ? "Unmute" : "Mute"}
          </button>
        )}
        {state === "shown" && (
          <button
            title="F11"
            onClick={() => {
              setFull(!full);
              canvas.current?.focus();
            }}
          >
            <Icon name="full" />
            {full ? "Exit full screen" : "Full screen"}
          </button>
        )}
        {recording && (
          <button className="recording" onClick={() => recorder.current?.stop()}>
            Stop recording {Math.floor(recorded / 60)}:{String(recorded % 60).padStart(2, "0")}
          </button>
        )}
        {state === "shown" && (
          <div className="tools" ref={tools} onKeyDown={(event) => event.key === "Escape" && setMenu(false)}>
            <button aria-expanded={menu} onClick={() => setMenu(!menu)}><Icon name="more" />More</button>
            {menu && (
              <div className="menu" onClick={() => (setMenu(false), canvas.current?.focus())}>
                {displays > 1 && shown !== EXTRA && (
                  <button onClick={() => show((shown + 1) % displays)}>Next display</button>
                )}
                <button onClick={props.onTalk}>Write a message</button>
                <button onClick={() => void picture()}>Take a screenshot</button>
                {!watching && <button
                  disabled={typing}
                  title="Click where it belongs first. For places that take no paste. A new line presses Enter"
                  onClick={() => void type()}
                >
                  Type the copied text there
                </button>}
                {!recording && <button onClick={() => void record()}>Record the screen</button>}
                <button title="Shows another display at the same time" onClick={() => void openSecond()}>
                  {second ? "Go to the second window" : "Open a second window"}
                </button>
                {!watching && <button
                  disabled={second}
                  title={second ? "Close the second window first" : undefined}
                  onClick={() => (extra ? show(shown === EXTRA ? 0 : EXTRA) : tell(noExtra))}
                >
                  {shown === EXTRA ? "Main display" : "Extra display"}
                </button>}
                {!watching && <button
                  disabled={hiding}
                  title={`Whoever is at ${name} ${hidden ? "sees its screen again" : "sees only black and cannot use it"}`}
                  onClick={() => void hide(!hidden)}
                >
                  {hidden ? "Show it there" : "Hide it there"}
                </button>}
                {props.system && !watching && (
                  <div className="part" role="group" aria-label="Press there">
                    <span>Press there</span>
                    {SHORTCUTS[props.system].map((shortcut) => (
                      <button
                        key={shortcut.name}
                        onClick={() => void press(props.windows ? shortcut.pc : shortcut.mac).catch(() => {})}
                      >
                        {shortcut.name}
                      </button>
                    ))}
                  </div>
                )}
                <div className="part quality zooms" role="group" aria-label="Zoom">
                  <span title="Move the pointer to an edge to see the rest">Zoom</span>
                  {ZOOMS.map((size) => (
                    <button key={size} aria-pressed={zoom === size} onClick={() => magnify(size)}>
                      {size * 100}%
                    </button>
                  ))}
                </div>
                <div className="part quality" role="group" aria-label="Quality">
                  <span>Quality</span>
                  {QUALITIES.map(([label, about], number) => (
                    <button
                      key={label}
                      title={about}
                      aria-pressed={quality === number}
                      onClick={() => choose(number as Quality)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}
        <button className="end" onClick={props.onClose}>{state === "shown" ? "End" : "Close"}</button>
      </header>
      <div className="view">
        <canvas ref={canvas} tabIndex={0} className={state === "shown" ? undefined : "unseen"} aria-label={`Screen of ${name}`} />
        <div ref={pointer} className="pointer" hidden aria-hidden="true">
          <svg viewBox="0 0 14 21"><path d="M1 1v16l4-4 3 7 2.6-1.1-3-6.9H13z" /></svg>
        </div>
        {over && <p className="over">Drop to send to {name}</p>}
        {sending && moving ? (
          <p className="hint" role="status">
            {moving.name === null
              ? `Waiting for ${name} to accept the files`
              : `${moving.paused ? "Paused:" : "Sending"} ${moving.name}, ${moving.percent}%`}
            <button onClick={() => void api.filesStop(false).catch(() => {})}>Stop</button>
          </p>
        ) : typing ? (
          <p className="hint" role="status">
            Typing on {name}
            <button onClick={() => void api.screenTypeStop().catch(() => {})}>Stop</button>
          </p>
        ) : dropped ? (
          <p className="hint" role="status">{dropped}</p>
        ) : (state === "shown" || saved) && hint && (
          <p className="hint" role="status">
            {hint}
            {saved && <button onClick={() => void api.recordShow().catch((why) => tell(String(why)))}>Show</button>}
          </p>
        )}
        {state !== "shown" && (
          <div className="wait" role="status">
            <h2>{title}</h2>
            <p>{detail}</p>
            {state === "over" && (
              <button
                onClick={() => {
                  // From the beginning.
                  granted.current = dark.current = false;
                  lost.current = undefined;
                  busy.current = display.current = 0;
                  setShown(0);
                  ask();
                }}
              >
                Try again
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
