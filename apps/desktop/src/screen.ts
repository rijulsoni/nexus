import { api, EXTRA, type Input, type Room, type System } from "./api";

/** Physical keys by their USB number, which means the same on every system. */
const KEYS: Record<string, number> = {
  Enter: 0x28, Escape: 0x29, Backspace: 0x2a, Tab: 0x2b, Space: 0x2c, Minus: 0x2d, Equal: 0x2e,
  BracketLeft: 0x2f, BracketRight: 0x30, Backslash: 0x31, Semicolon: 0x33, Quote: 0x34,
  Backquote: 0x35, Comma: 0x36, Period: 0x37, Slash: 0x38, CapsLock: 0x39, PrintScreen: 0x46,
  ScrollLock: 0x47, Pause: 0x48, Insert: 0x49, Home: 0x4a, PageUp: 0x4b, Delete: 0x4c, End: 0x4d,
  PageDown: 0x4e, ArrowRight: 0x4f, ArrowLeft: 0x50, ArrowDown: 0x51, ArrowUp: 0x52, NumLock: 0x53,
  NumpadDivide: 0x54, NumpadMultiply: 0x55, NumpadSubtract: 0x56, NumpadAdd: 0x57,
  NumpadEnter: 0x58, Numpad0: 0x62, NumpadDecimal: 0x63, IntlBackslash: 0x64, ContextMenu: 0x65,
  NumpadEqual: 0x67, ControlLeft: 0xe0, ShiftLeft: 0xe1, AltLeft: 0xe2, MetaLeft: 0xe3,
  ControlRight: 0xe4, ShiftRight: 0xe5, AltRight: 0xe6, MetaRight: 0xe7,
};
export function usageOf(code: string): number | undefined {
  if (/^Key[A-Z]$/.test(code)) return 0x04 + code.charCodeAt(3) - 65;
  const digit = /^(Digit|Numpad)([1-9])$/.exec(code);
  if (digit) return (digit[1] === "Digit" ? 0x1e : 0x59) + Number(digit[2]) - 1;
  if (code === "Digit0") return 0x27;
  const f = /^F(\d+)$/.exec(code);
  if (f && Number(f[1]) <= 12) return 0x3a + Number(f[1]) - 1;
  if (f && Number(f[1]) <= 24) return 0x68 + Number(f[1]) - 13;
  return KEYS[code];
}

/** How much larger than the window the picture can be. */
export const ZOOMS = [1, 1.5, 2, 3] as const;
export type Zoom = (typeof ZOOMS)[number];
/** What is seen of a larger picture: which part of it is in the middle, from 0 to 1. */
type Part = { zoom: Zoom; x: number; y: number };
const parts = new WeakMap<HTMLCanvasElement, Part>();
const WHOLE: Part = { zoom: 1, x: 0.5, y: 0.5 };

/**
 * How many pixels of the display the picture can have. An enlarged one gets more, so that its text
 * is sharp. A display that is only for this window is as large as the window, and stays so.
 */
export function roomIn(canvas: HTMLCanvasElement, display: number): Room {
  const zoom = display === EXTRA ? 1 : (parts.get(canvas) ?? WHOLE).zoom;
  const [width, height] = pixels(canvas);
  return [Math.floor(width * zoom), Math.floor(height * zoom), display];
}
/** Of the place for the picture. */
function pixels(canvas: HTMLCanvasElement): [number, number] {
  const { width, height } = canvas.parentElement!.getBoundingClientRect();
  return [Math.floor(width * devicePixelRatio), Math.floor(height * devicePixelRatio)];
}

/** Makes the picture larger or smaller, around what is in the middle now. */
export function enlarge(canvas: HTMLCanvasElement, zoom: Zoom) {
  parts.set(canvas, zoom === 1 ? WHOLE : { ...(parts.get(canvas) ?? WHOLE), zoom });
  place(canvas);
}

/**
 * Centres the picture in its parent, as large as it can be, or the chosen part of a larger one. One that nearly fits already is not
 * scaled at all, and begins on a whole pixel: anything else blurs text.
 */
export function place(canvas: HTMLCanvasElement) {
  const [width, height] = pixels(canvas);
  const part = parts.get(canvas) ?? WHOLE;
  let scale = Math.min(width / canvas.width, height / canvas.height);
  if (scale >= 1 && scale < 1.02) scale = 1;
  scale *= part.zoom;
  // No further than its edges.
  const from = (free: number, size: number, at: number) =>
    css(Math.floor(free >= 0 ? free / 2 : Math.min(0, Math.max(free, (free + size) / 2 - at * size))));
  const css = (pixels: number) => `${pixels / devicePixelRatio}px`;
  const [w, h] = [canvas.width * scale, canvas.height * scale];
  Object.assign(canvas.style, {
    width: css(w),
    height: css(h),
    left: from(width - w, w, part.x),
    top: from(height - h, h, part.y),
  });
  mark(canvas);
}

/** What shows the pointer of the other computer, and where it is there, both from 0 to 1. */
const marks = new WeakMap<HTMLCanvasElement, { drawn: HTMLElement; x: number; y: number }>();
function mark(canvas: HTMLCanvasElement) {
  const at = marks.get(canvas);
  if (!at) return;
  const { left, top, width, height } = canvas.style;
  Object.assign(at.drawn.style, {
    left: `calc(${left} + ${width} * ${at.x})`,
    top: `calc(${top} + ${height} * ${at.y})`,
  });
}
/** Shows it where `place` says, as it comes with `POINTER`. Nothing hides it. */
export function pointAt(canvas: HTMLCanvasElement, drawn: HTMLElement, place: Uint8Array) {
  drawn.hidden = place.length !== 4;
  if (drawn.hidden) return;
  const parts = new DataView(place.buffer, place.byteOffset, 4);
  marks.set(canvas, { drawn, x: parts.getUint16(0) / 65535, y: parts.getUint16(2) / 65535 });
  mark(canvas);
}

/** How near to an edge the pointer moves an enlarged picture, as a part of the window. */
const BAND = 0.1;
/** How fast it moves at the very edge, in windows a second. */
const SPEED = 1.1;

/** Moves the picture by so many windows. False if it does not go further there. */
function shift(canvas: HTMLCanvasElement, x: number, y: number): boolean {
  const part = parts.get(canvas);
  if (!part) return false;
  const view = canvas.parentElement!.getBoundingClientRect();
  const area = canvas.getBoundingClientRect();
  const along = (at: number, by: number, room: number, size: number) => {
    const half = room / size / 2;
    return half >= 0.5 ? 0.5 : Math.min(1 - half, Math.max(half, Math.min(1 - half, Math.max(half, at)) + (by * room) / size));
  };
  const next = {
    ...part,
    x: along(part.x, x, view.width, area.width),
    y: along(part.y, y, view.height, area.height),
  };
  if (next.x === part.x && next.y === part.y) return false;
  parts.set(canvas, next);
  place(canvas);
  return true;
}
/** Which way the pointer pushes the picture there, from -1 to 1. */
function push(at: number, from: number, size: number): number {
  const share = (at - from) / size;
  if (share < BAND) return Math.max(-1, share / BAND - 1);
  return share > 1 - BAND ? Math.min(1, (share - 1) / BAND + 1) : 0;
}

/** After so many pictures the decoder is known to work. */
const SETTLED = 60;

/** Shows H.264 with start codes on a canvas, each picture as soon as it is there. */
export class Player {
  private decoder?: VideoDecoder;
  private codec = "";
  private count = 0;
  /** Everything since the last whole picture, to start again with another decoder. Absent once
   * this one has proved itself. */
  private since?: { key: boolean; data: Uint8Array }[] = [];
  private started = false;
  private unanswered = 0;
  private software = false;
  /** For finding out what is slow. */
  get kind() {
    return this.software ? "in software" : "by the video chip if possible";
  }
  received = 0;
  shown = 0;

  constructor(
    private canvas: HTMLCanvasElement,
    private onShown: () => void,
    private onError: (reason: string) => void,
  ) {}

  /** Resolves once the decoder has room for more. */
  async add(bytes: Uint8Array) {
    const key = bytes[0] === 1;
    this.received++;
    this.accept(key, bytes.subarray(1));
    while ((this.decoder?.decodeQueueSize ?? 0) > 1) {
      const decoder = this.decoder!;
      // The timer is for a decoder that never says anything.
      const waited = await new Promise<boolean>((done) => {
        const timer = setTimeout(() => done(true), 100);
        decoder.ondequeue = () => {
          clearTimeout(timer);
          done(false);
        };
      });
      if (waited) break;
    }
  }

  private accept(key: boolean, data: Uint8Array) {
    if (key) this.started = true;
    // Without the first whole picture there is nothing to build on.
    if (!this.started) return;
    if (this.shown > SETTLED) this.since = undefined;
    else if (key) this.since = [];
    this.since?.push({ key, data });
    try {
      this.decode(key, data);
      // Some video chips take pictures and give none back.
      if (++this.unanswered > 20 && !this.software && this.since) this.useSoftware();
    } catch (reason) {
      this.fail(String(reason));
    }
  }

  private decode(key: boolean, data: Uint8Array) {
    if (key) this.prepare(data);
    if (this.decoder?.state !== "configured") return;
    this.decoder.decode(
      new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp: this.count++ * 33_333, data }),
    );
  }

  private useSoftware() {
    this.software = true;
    this.close();
    this.unanswered = 0;
    for (const { key, data } of this.since ?? []) this.decode(key, data);
  }

  private fail(reason: string) {
    if (this.software || !this.since) return this.onError(reason);
    try {
      this.useSoftware();
    } catch (again) {
      this.onError(String(again));
    }
  }

  private prepare(data: Uint8Array) {
    // The unit after the first start code says which kind of H.264 follows.
    const kind = [...data.subarray(5, 8)].map((byte) => byte.toString(16).padStart(2, "0"));
    const codec = `avc1.${kind.join("")}`;
    if (codec === this.codec) return;
    this.close();
    const draw = this.canvas.getContext("2d", { alpha: false, desynchronized: true });
    const decoder = new VideoDecoder({
      output: (picture) => {
        const { displayWidth: width, displayHeight: height } = picture;
        if (this.canvas.width !== width || this.canvas.height !== height) {
          this.canvas.width = width;
          this.canvas.height = height;
          place(this.canvas);
        }
        draw?.drawImage(picture, 0, 0);
        picture.close();
        if (decoder !== this.decoder) return;
        this.unanswered = 0;
        this.shown++;
        this.onShown();
      },
      error: (reason) => decoder === this.decoder && this.fail(reason.message),
    });
    this.decoder = decoder;
    decoder.configure({
      codec,
      optimizeForLatency: true,
      hardwareAcceleration: this.software ? "prefer-software" : "no-preference",
    });
    this.codec = codec;
  }

  close() {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = undefined;
    this.codec = "";
  }
}

/** How long sound waits, so that pieces which come a little late leave no gap. */
const AHEAD = 0.06;
const LATE = 0.3;
const HERTZ = 48_000;

/** Plays the sound that comes among the pictures: two bytes for the left, two for the right. */
export class Sound {
  private context?: AudioContext;
  /** Everything goes through here, and then to the speakers. */
  private all?: GainNode;
  private speakers?: GainNode;
  private tapped?: MediaStreamAudioDestinationNode;
  /** When the last piece ends. */
  private until = 0;
  muted = false;

  private open(): AudioContext {
    if (!this.context) {
      this.context = new AudioContext({ sampleRate: HERTZ, latencyHint: "interactive" });
      this.all = this.context.createGain();
      this.speakers = this.context.createGain();
      this.speakers.gain.value = this.muted ? 0 : 1;
      this.all.connect(this.speakers).connect(this.context.destination);
    }
    if (this.context.state === "suspended") void this.context.resume().catch(() => {});
    return this.context;
  }

  /** Somebody hears it, or a recording has it. */
  get needed() {
    return !this.muted || this.tapped !== undefined;
  }

  /** The sound for a recording, which has it even while it is muted here. */
  tap(): MediaStream {
    this.untap();
    this.tapped = this.open().createMediaStreamDestination();
    this.all!.connect(this.tapped);
    return this.tapped.stream;
  }
  untap() {
    if (this.tapped) this.all?.disconnect(this.tapped);
    this.tapped = undefined;
  }

  add(bytes: Uint8Array) {
    const length = Math.floor(bytes.length / 4);
    if (!this.needed || !length) return;
    // Only now, because a computer that plays nothing needs none.
    const context = this.open();
    const now = context.currentTime;
    if (this.until < now) this.until = now + AHEAD;
    // Rather a gap than sound that runs behind the picture.
    if (this.until > now + LATE) return;
    const piece = context.createBuffer(2, length, HERTZ);
    const values = new DataView(bytes.buffer, bytes.byteOffset, length * 4);
    for (const side of [0, 1]) {
      const to = piece.getChannelData(side);
      for (let at = 0; at < length; at++) to[at] = values.getInt16(at * 4 + side * 2, true) / 32768;
    }
    const source = context.createBufferSource();
    source.buffer = piece;
    source.connect(this.all!);
    source.start(this.until);
    this.until += length / HERTZ;
  }

  mute(muted: boolean) {
    this.muted = muted;
    // What was planned already goes quiet as well.
    if (this.speakers) this.speakers.gain.value = muted ? 0 : 1;
  }

  close() {
    void this.context?.close().catch(() => {});
  }
}

export const FULL_SCREEN = "F11";
const BUTTONS = ["left", "middle", "right"] as const;

const [CONTROL, SHIFT, ALT, COMMAND] = [0xe0, 0xe1, 0xe2, 0xe3];
const [ESCAPE, TAB, SPACE, UP] = [0x29, 0x2b, 0x2c, 0x52];
/**
 * What the computer here would take for itself, by the system there: a name, then the keys to press
 * on a Mac here and on a PC here. Between a Mac and a PC the other side translates them, as it
 * does with everything that is typed.
 */
export const SHORTCUTS: Record<System, { name: string; mac: number[]; pc: number[] }[]> = {
  windows: [
    { name: "Start menu", mac: [COMMAND, SPACE], pc: [COMMAND] },
    { name: "Switch windows", mac: [CONTROL, ALT, TAB], pc: [CONTROL, ALT, TAB] },
    { name: "Task Manager", mac: [CONTROL, SHIFT, ESCAPE], pc: [CONTROL, SHIFT, ESCAPE] },
  ],
  mac: [
    { name: "Spotlight", mac: [COMMAND, SPACE], pc: [CONTROL, SPACE] },
    { name: "Mission Control", mac: [CONTROL, UP], pc: [COMMAND, UP] },
    { name: "Force Quit", mac: [COMMAND, ALT, ESCAPE], pc: [CONTROL, ALT, ESCAPE] },
  ],
};
/** Presses them one after the other, and lets go in the opposite order. */
export async function press(keys: number[]) {
  const all = (down: boolean): Input[] => keys.map((usage) => ({ kind: "key", usage, down }));
  await api.screenInput(all(true));
  // Some shortcuts of a system are missed when they are too short.
  await new Promise((done) => setTimeout(done, 60));
  await api.screenInput(all(false).reverse());
}

/** Sends what is done on the canvas, which shows that display. Returns what ends it. */
export function follow(canvas: HTMLCanvasElement, display: () => number): () => void {
  let waiting: Input[] = [];
  let busy = false;
  const keys = new Set<number>();
  const buttons = new Set<"left" | "middle" | "right">();
  const end = new AbortController();

  // One message at a time, so that they arrive in order.
  async function flush() {
    if (busy) return;
    busy = true;
    while (waiting.length) {
      const inputs = waiting;
      waiting = [];
      await api.screenInput(inputs).catch(() => {});
    }
    busy = false;
  }
  function send(input: Input) {
    const last = waiting[waiting.length - 1];
    if (input.kind === "point" && last?.kind === "point") waiting.pop();
    waiting.push(input);
    void flush();
  }
  function point(event: PointerEvent) {
    const area = canvas.getBoundingClientRect();
    const share = (at: number, size: number) => Math.min(1, Math.max(0, at / size));
    send({
      kind: "point",
      display: display(),
      x: share(event.clientX - area.left, area.width),
      y: share(event.clientY - area.top, area.height),
    });
  }
  // While the pointer is near an edge, an enlarged picture moves under it.
  let near: PointerEvent | undefined;
  let frame = 0;
  let then = 0;
  function glide(now: number) {
    frame = 0;
    if (!near) return;
    const view = canvas.parentElement!.getBoundingClientRect();
    const [x, y] = [push(near.clientX, view.left, view.width), push(near.clientY, view.top, view.height)];
    const step = (SPEED * Math.min(50, then ? now - then : 0)) / 1000;
    if (!x && !y) return void (then = 0);
    // The first time only says when it began.
    if (then && !shift(canvas, x * step, y * step)) return void (then = 0);
    if (then) point(near);
    then = now;
    frame = requestAnimationFrame(glide);
  }
  function watch(event?: PointerEvent) {
    near = event;
    if (!event) then = 0;
    else if (!frame && parts.get(canvas)?.zoom) frame = requestAnimationFrame(glide);
  }
  function key(usage: number, down: boolean) {
    if (down) keys.add(usage);
    else if (!keys.delete(usage)) return;
    send({ kind: "key", usage, down });
  }
  function letGo() {
    for (const usage of [...keys].reverse()) key(usage, false);
    for (const button of buttons) send({ kind: "button", button, down: false });
    buttons.clear();
  }
  function press(event: PointerEvent, down: boolean) {
    const button = BUTTONS[event.button];
    if (!button) return;
    event.preventDefault();
    point(event);
    if (down) buttons.add(button);
    else if (!buttons.delete(button)) return;
    send({ kind: "button", button, down });
  }

  const on = { signal: end.signal };
  canvas.addEventListener("pointermove", (event) => (point(event), watch(event)), on);
  // There may be a strip around the picture. Whoever crosses it wants to be at the very edge there.
  canvas.addEventListener("pointerleave", (event) => (point(event), watch()), on);
  canvas.addEventListener(
    "pointerdown",
    (event) => {
      canvas.focus();
      canvas.setPointerCapture(event.pointerId);
      press(event, true);
    },
    on,
  );
  canvas.addEventListener("pointerup", (event) => press(event, false), on);
  canvas.addEventListener("pointercancel", () => (watch(), letGo()), on);
  // A second button during a press is reported as a movement.
  canvas.addEventListener(
    "pointermove",
    (event) => event.button >= 0 && press(event, (event.buttons & [1, 4, 2][event.button]) !== 0),
    on,
  );
  canvas.addEventListener("contextmenu", (event) => event.preventDefault(), on);
  canvas.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const step = event.deltaMode === 1 ? 33 : 1;
      send({ kind: "wheel", x: 0 - event.deltaX * step, y: 0 - event.deltaY * step });
    },
    { ...on, passive: false },
  );
  canvas.addEventListener(
    "keydown",
    (event) => {
      event.preventDefault();
      // Goes on to the viewer, which makes it full screen.
      if (event.code === FULL_SCREEN) return;
      event.stopPropagation();
      const usage = usageOf(event.code);
      if (usage === undefined) return;
      key(usage, true);
      // macOS does not report the release of a key while Command is held, nor that of Caps Lock.
      if (usage === 0x39 || (event.metaKey && usage < 0xe0)) key(usage, false);
    },
    on,
  );
  canvas.addEventListener(
    "keyup",
    (event) => {
      event.preventDefault();
      const usage = usageOf(event.code);
      if (usage !== undefined) key(usage, false);
    },
    on,
  );
  canvas.addEventListener("blur", letGo, on);
  window.addEventListener("blur", letGo, on);
  canvas.focus();
  return () => {
    watch();
    letGo();
    end.abort();
  };
}
