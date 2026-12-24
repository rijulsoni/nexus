import { useEffect, useRef, useState } from "react";
import { api, EXTRA, SOUND } from "./api";
import { NOT_ALLOWED } from "./Browse";
import { Recorder, screenshot } from "./recorder";
import { follow, FULL_SCREEN, place, Player, roomIn, Sound } from "./screen";

/** The screen of another computer, used as if one sat in front of it. */
export function Viewer(props: { peer: string; name: string; onClose: () => void }) {
  const { peer, name } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [state, setState] = useState<"asking" | "starting" | "shown" | "over">("asking");
  const [reason, setReason] = useState<string>();
  const [full, setFull] = useState(false);
  const [flow, setFlow] = useState("");
  const [heard, setHeard] = useState(false);
  const [muted, setMuted] = useState(false);
  const sound = useRef<Sound>(undefined);
  const [displays, setDisplays] = useState(1);
  const [extra, setExtra] = useState(false);
  const [shown, setShown] = useState(0);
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
  }
  const ended = useRef(false);
  // The same number, for what runs outside of drawing.
  const display = useRef(0);
  function show(number: number) {
    display.current = number;
    setShown(number);
    void api.screenRoom(roomIn(canvas.current!.parentElement!, number)).catch(() => {});
    canvas.current?.focus();
  }

  /** Turns the screen black for whoever is there. */
  async function hide(on: boolean) {
    canvas.current?.focus();
    setHiding(true);
    try {
      await api.screenHide(peer, on);
      setHidden(on);
      tell(on ? `The screen of ${name} is black there, and its keyboard and mouse do nothing. It shows again when you end this.` : undefined);
    } catch (why) {
      const text = String(why);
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
    display.current = 0;
    ended.current = false;
    setShown(0);
    const view = canvas.current.parentElement!;
    let current = true;
    let started = false;
    // While a window is being dragged larger, its size changes all the time.
    let settling: ReturnType<typeof setTimeout> | undefined;
    const resized = new ResizeObserver(() => {
      if (canvas.current) place(canvas.current);
      clearTimeout(settling);
      settling = setTimeout(() => started && void api.screenRoom(roomIn(view, display.current)).catch(() => {}), 200);
    });
    resized.observe(view);
    let release: (() => void) | undefined;
    const over = (why?: string) => {
      if (!current) return;
      current = false;
      ended.current = true;
      recorder.current?.stop();
      release?.();
      setReason(why);
      setState("over");
    };
    const player = new Player(
      canvas.current,
      () => {
        recorder.current?.shown();
        if (!current || release || !canvas.current) return;
        setState("shown");
        release = follow(canvas.current);
      },
      (why) => {
        void api.controlLeave();
        over(`the picture could not be shown: ${why}`);
      },
    );
    // Later, because development mounts everything twice and only the second time counts.
    const start = setTimeout(() => {
      started = true;
      api.screenStart(peer, roomIn(view), async (picture) => {
        if (current && picture[0] === SOUND) {
          speaker.add(picture.subarray(1));
          setHeard(true);
        } else if (current) await player.add(picture);
        return current;
      }).catch((why) => over(String(why)));
    });
    const speaker = new Sound();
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
          if (outgoing.granted) setState((now) => (now === "asking" ? "starting" : now));
        } else {
          over(note?.peer === peer ? note.text : undefined);
        }
      }, () => {});
    }, 700);
    return () => {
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
      if (started) void api.controlLeave();
    };
  }, [peer]);

  const title = {
    asking: `Asking ${name}`,
    starting: "Waiting for the picture",
    shown: name,
    over: "Not connected to the screen",
  }[state];
  const detail = {
    asking: "Press Allow there. The question stays open for a minute.",
    starting: "This takes a moment.",
    shown: "",
    over: reason ? reason[0].toUpperCase() + reason.slice(1).replace(/\.$/, "") + "." : "It has ended.",
  }[state];

  return (
    <div className={full ? "viewer full" : "viewer"} role="dialog" aria-label={`Screen of ${name}`}>
      <header data-tauri-drag-region>
        <strong className="grow" data-tauri-drag-region title={flow}>
          {name}
        </strong>
        {state === "shown" && displays > 1 && shown !== EXTRA && (
          <button onClick={() => show((shown + 1) % displays)}>Next display</button>
        )}
        {state === "shown" && heard && (
          <button
            onClick={() => {
              sound.current?.mute(!muted);
              setMuted(!muted);
              canvas.current?.focus();
            }}
          >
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
            <button aria-expanded={menu} onClick={() => setMenu(!menu)}>More</button>
            {menu && (
              <div className="menu" onClick={() => (setMenu(false), canvas.current?.focus())}>
                <button onClick={() => void picture()}>Take a screenshot</button>
                {!recording && <button onClick={() => void record()}>Record the screen</button>}
                <button
                  onClick={() => {
                    if (extra) return show(shown === EXTRA ? 0 : EXTRA);
                    tell(
                      `${name} cannot add a display yet. If it is a Windows PC, open NEXUS there and follow Settings, Extra display. Then open its screen again.`,
                    );
                  }}
                >
                  {shown === EXTRA ? "Main display" : "Extra display"}
                </button>
                <button
                  disabled={hiding}
                  title={`Whoever is at ${name} ${hidden ? "sees its screen again" : "sees only black and cannot use it"}`}
                  onClick={() => void hide(!hidden)}
                >
                  {hidden ? "Show it there" : "Hide it there"}
                </button>
              </div>
            )}
          </div>
        )}
        <button onClick={props.onClose}>{state === "shown" ? "End" : "Close"}</button>
      </header>
      <div className="view">
        <canvas ref={canvas} tabIndex={0} className={state === "shown" ? undefined : "unseen"} aria-label={`Screen of ${name}`} />
        {(state === "shown" || saved) && hint && (
          <p className="hint" role="status">
            {hint}
            {saved && <button onClick={() => void api.recordShow().catch((why) => tell(String(why)))}>Show</button>}
          </p>
        )}
        {state !== "shown" && (
          <div className="wait" role="status">
            <h2>{title}</h2>
            <p>{detail}</p>
          </div>
        )}
      </div>
    </div>
  );
}
