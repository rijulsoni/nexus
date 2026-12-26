import { useEffect, useRef, useState } from "react";
import { api, EXTRA, POINTER, readLabels, readQuality, readSecond } from "./api";
import { enlarge, follow, FULL_SCREEN, place, Player, pointAt, roomIn, ZOOMS, type Zoom } from "./screen";

/** Another display of the computer whose screen the main window shows. It closes with that. */
export function Second() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const pointer = useRef<HTMLDivElement>(null);
  const [name, setName] = useState("the other computer");
  const [displays, setDisplays] = useState(1);
  const [shown, setShown] = useState(false);
  const [full, setFull] = useState(false);
  const [zoom, setZoom] = useState<Zoom>(1);
  const [error, setError] = useState<string>();
  const [number, setNumber] = useState(readSecond);
  // The same, for what runs outside of drawing.
  const display = useRef(number);
  const fit = useRef(() => {});

  useEffect(() => {
    const view = canvas.current!.parentElement!;
    let current = true;
    let started = false;
    let release: (() => void) | undefined;
    let settling: ReturnType<typeof setTimeout> | undefined;
    let quality: ReturnType<typeof readQuality> = 0;
    fit.current = () => {
      if (started && current) void api.screenRoom(roomIn(canvas.current!, display.current), quality, true).catch(() => {});
    };
    const resized = new ResizeObserver(() => {
      if (canvas.current) place(canvas.current);
      clearTimeout(settling);
      settling = setTimeout(() => fit.current(), 200);
    });
    resized.observe(view);
    const end = (why: string) => {
      if (!current) return;
      current = false;
      release?.();
      if (pointer.current) pointer.current.hidden = true;
      setError(why);
    };
    const player = new Player(
      canvas.current!,
      () => {
        if (!current || release || !canvas.current) return;
        setShown(true);
        release = follow(canvas.current, () => display.current);
      },
      (why) => end(`The picture could not be shown: ${why}`),
    );
    // Later, because development mounts everything twice and only the second time counts.
    const start = setTimeout(async () => {
      try {
        const { outgoing } = await api.controlStatus();
        if (!outgoing?.screen) throw "The screen of the other computer is not shown any more.";
        if (!current) return;
        setName(readLabels()[outgoing.peer]?.name || "the other computer");
        setDisplays(outgoing.displays ?? 1);
        quality = readQuality(outgoing.peer);
        started = true;
        await api.screenMore(roomIn(canvas.current!, display.current), quality, async (picture) => {
          if (current && picture[0] === POINTER) {
            if (canvas.current && pointer.current) pointAt(canvas.current, pointer.current, picture.subarray(1));
          } else if (current) await player.add(picture);
          return current;
        });
        end("That computer stopped showing this display. Close this window and open it again.");
      } catch (why) {
        end(String(why));
      }
    });
    return () => {
      current = false;
      clearTimeout(start);
      clearTimeout(settling);
      resized.disconnect();
      release?.();
      player.close();
    };
  }, []);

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

  function next() {
    display.current = (display.current + 1) % displays;
    setNumber(display.current);
    fit.current();
    canvas.current?.focus();
  }
  function magnify() {
    const larger = ZOOMS[(ZOOMS.indexOf(zoom) + 1) % ZOOMS.length];
    enlarge(canvas.current!, larger);
    setZoom(larger);
    fit.current();
    canvas.current?.focus();
  }
  const which = number === EXTRA ? "Extra display" : `Display ${number + 1}`;

  return (
    <div className={full ? "viewer second full" : "viewer second"}>
      <header>
        <strong className="grow">{which} of {name}</strong>
        {shown && !error && displays > 1 && number !== EXTRA && <button onClick={next}>Next display</button>}
        {shown && !error && (
          <button title="Move the pointer to an edge to see the rest" onClick={magnify}>Zoom {zoom * 100}%</button>
        )}
        {shown && !error && (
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
      </header>
      <div className="view">
        <canvas ref={canvas} tabIndex={0} className={shown && !error ? undefined : "unseen"} aria-label={`${which} of ${name}`} />
        <div ref={pointer} className="pointer" hidden aria-hidden="true">
          <svg viewBox="0 0 14 21"><path d="M1 1v16l4-4 3 7 2.6-1.1-3-6.9H13z" /></svg>
        </div>
        {(!shown || error) && (
          <div className="wait" role="status">
            <h2>{error ? "Not connected to this display" : "Waiting for the picture"}</h2>
            <p>{error ?? "This takes a moment."}</p>
          </div>
        )}
      </div>
    </div>
  );
}
