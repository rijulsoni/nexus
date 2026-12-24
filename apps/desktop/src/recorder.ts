import { api } from "./api";
import type { Sound } from "./screen";

/** The first that works is taken. Macs and most PCs can do the first. */
const KINDS = [
  ["video/mp4;codecs=avc1.640033,mp4a.40.2", "mp4"],
  ["video/mp4", "mp4"],
  ["video/webm;codecs=vp9,opus", "webm"],
  ["video/webm", "webm"],
] as const;
const RATE = 30;
/** Bits for each pixel of a second. Text stays readable, and an hour of 1080p has at most 4 GB. */
const BITS = 4.5;
/** A still screen is drawn again after so many milliseconds, or its time would be missing. */
const STILL = 500;

/** A name that sorts by time and is allowed everywhere. */
function nameNow(kind: string): string {
  const now = new Date();
  const two = (value: number) => String(value).padStart(2, "0");
  const day = [now.getFullYear(), two(now.getMonth() + 1), two(now.getDate())].join("-");
  return `NEXUS ${day} at ${[now.getHours(), now.getMinutes(), now.getSeconds()].map(two).join(".")}.${kind}`;
}

/** Saves the picture as it is now in Downloads. */
export async function screenshot(canvas: HTMLCanvasElement) {
  const picture = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
  if (!picture) throw "the picture could not be made";
  await api.screenshotSave(nameNow("png"), new Uint8Array(await picture.arrayBuffer()));
}

/** Records what a canvas shows, the pointer on it, and the sound, into a file in Downloads. */
export class Recorder {
  readonly since = Date.now();
  /** Resolves once the file is complete, and fails with the reason when it is not. */
  readonly saved: Promise<void>;
  private canvas = document.createElement("canvas");
  private paint = this.canvas.getContext("2d", { alpha: false })!;
  private recorder: MediaRecorder;
  private timer: ReturnType<typeof setInterval>;
  private end = new AbortController();
  private pointer?: { x: number; y: number };
  private changed = true;
  private drawn = 0;

  /** Call it from a click, or the sound may not be allowed to begin. */
  static async start(from: HTMLCanvasElement, sound: Sound): Promise<Recorder> {
    const kind = KINDS.find(([type]) => window.MediaRecorder?.isTypeSupported(type));
    if (!kind) throw "this computer cannot make videos";
    const heard = sound.tap();
    try {
      await api.recordingStart(nameNow(kind[1]));
      return new Recorder(from, sound, heard, kind[0]);
    } catch (reason) {
      sound.untap();
      throw reason;
    }
  }

  private constructor(private from: HTMLCanvasElement, sound: Sound, heard: MediaStream, type: string) {
    // The size of a video cannot change, but the picture's can, so it is drawn into this one.
    const even = (size: number) => Math.max(2, Math.floor(size / 2) * 2);
    this.canvas.width = even(from.width);
    this.canvas.height = even(from.height);
    const on = { signal: this.end.signal };
    from.addEventListener("pointermove", (event) => {
      const area = from.getBoundingClientRect();
      this.pointer = { x: (event.clientX - area.left) / area.width, y: (event.clientY - area.top) / area.height };
      this.changed = true;
    }, on);
    from.addEventListener("pointerleave", () => {
      this.pointer = undefined;
      this.changed = true;
    }, on);

    const stream = this.canvas.captureStream(RATE);
    for (const track of heard.getAudioTracks()) stream.addTrack(track);
    this.recorder = new MediaRecorder(stream, {
      mimeType: type,
      videoBitsPerSecond: Math.round(this.canvas.width * this.canvas.height * BITS),
      audioBitsPerSecond: 160_000,
    });
    // One after the other, or the file would be shuffled.
    let writing = Promise.resolve();
    let trouble: unknown;
    this.recorder.ondataavailable = ({ data }) => {
      if (!data.size) return;
      writing = writing.then(async () => {
        if (trouble === undefined) await api.recordingAdd(new Uint8Array(await data.arrayBuffer()));
      }).catch((reason) => {
        trouble ??= reason;
        this.stop();
      });
    };
    this.saved = new Promise((done, failed) => {
      this.recorder.onerror = (event) => {
        trouble ??= (event as ErrorEvent).error ?? "the recording broke off";
        this.stop();
      };
      this.recorder.onstop = async () => {
        this.stop();
        sound.untap();
        for (const track of stream.getTracks()) track.stop();
        await writing;
        // What came until then is kept.
        await api.recordingEnd().catch((reason) => (trouble ??= reason));
        if (trouble === undefined) done();
        else failed(trouble);
      };
    });
    this.draw();
    this.recorder.start(1000);
    this.timer = setInterval(() => {
      if (this.changed || performance.now() - this.drawn > STILL) this.draw();
    }, 1000 / RATE);
  }

  /** There is a new picture. */
  shown() {
    this.changed = true;
    // Timers are slow while the window is covered.
    if (performance.now() - this.drawn > 2000 / RATE) this.draw();
  }

  private draw() {
    this.changed = false;
    this.drawn = performance.now();
    const { paint, from, pointer } = this;
    const { width, height } = this.canvas;
    const scale = Math.min(width / from.width, height / from.height);
    const [w, h] = [from.width * scale, from.height * scale];
    const [left, top] = [(width - w) / 2, (height - h) / 2];
    paint.fillStyle = "#000";
    paint.fillRect(0, 0, width, height);
    paint.drawImage(from, left, top, w, h);
    if (!pointer) return;
    // The picture has no pointer in it.
    const size = Math.max(14, height / 45);
    paint.save();
    paint.translate(left + pointer.x * w, top + pointer.y * h);
    paint.scale(size, size);
    paint.beginPath();
    for (const [x, y] of [[0, 0], [0, 1], [0.24, 0.78], [0.4, 1.14], [0.56, 1.07], [0.4, 0.72], [0.7, 0.7]]) paint.lineTo(x, y);
    paint.closePath();
    paint.lineWidth = 0.12;
    paint.lineJoin = "round";
    paint.strokeStyle = "#fff";
    paint.stroke();
    paint.fillStyle = "#000";
    paint.fill();
    paint.restore();
  }

  stop() {
    clearInterval(this.timer);
    this.end.abort();
    if (this.recorder.state !== "inactive") this.recorder.stop();
  }
}
