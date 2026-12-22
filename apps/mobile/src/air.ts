import type { Message } from "./link.ts";

export type Three = { x: number; y: number; z: number };

const dot = (a: Three, b: Three) => a.x * b.x + a.y * b.y + a.z * b.z;
const scaled = (a: Three, by: number): Three => ({ x: a.x * by, y: a.y * by, z: a.z * by });

/** Pressing the button shakes the phone, so the pointer waits this long before it follows. */
const SETTLE = 130;
const TAP = 230;
/** Radians per second below which a hand is only trembling. */
const STILL = 0.02;
/** Pixels for one radian of turning, before speed is counted. */
const REACH = 1100;

/** Points with the phone like a remote: the pointer follows while the button is held, and a
 *  short press clicks. Turns come in radians per second about the phone's own axes. */
export class Air {
  /** Up, seen from the phone. Starts as a phone lying flat. */
  private up: Three = { x: 0, y: 0, z: 1 };
  private since?: number;
  private emit: (message: Message) => void;

  constructor(emit: (message: Message) => void) {
    this.emit = emit;
  }

  /** `pull` points away from the ground when the phone rests. */
  gravity(pull: Three) {
    // Smoothed, because moving the hand pulls too.
    const mixed = {
      x: this.up.x * 0.9 + pull.x * 0.1,
      y: this.up.y * 0.9 + pull.y * 0.1,
      z: this.up.z * 0.9 + pull.z * 0.1,
    };
    const length = Math.hypot(mixed.x, mixed.y, mixed.z);
    if (length > 0.2) this.up = scaled(mixed, 1 / length);
  }

  press(now: number) {
    this.since = now;
  }

  release(now: number) {
    if (this.since !== undefined && now - this.since < TAP) this.emit({ t: "click", b: "left" });
    this.since = undefined;
  }

  /** The touch was taken away, which is not a click. */
  cancel() {
    this.since = undefined;
  }

  turned(rate: Three, seconds: number, now: number) {
    if (this.since === undefined || now - this.since < SETTLE) return;
    const { up } = this;
    // Measured against the ground, so it does not matter how the phone is tilted in the hand.
    const flat = { x: 1 - up.x * up.x, y: -up.x * up.y, z: -up.x * up.z };
    const length = Math.hypot(flat.x, flat.y, flat.z);
    if (length < 0.2) return;
    const left = dot(rate, up);
    const raised = dot(rate, flat) / length;
    const speed = Math.hypot(left, raised);
    if (speed < STILL) return;
    const gain = REACH * (1 + Math.min(1.5, speed * 0.6)) * Math.min(0.05, Math.max(0, seconds));
    const step = (value: number) => Math.max(-2000, Math.min(2000, Math.round(value * gain * 100) / 100));
    const [x, y] = [step(-left), step(-raised)];
    if (x || y) this.emit({ t: "move", x, y });
  }
}
