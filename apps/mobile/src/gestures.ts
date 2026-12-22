import type { Message } from "./link.ts";

export type Touch = { id: string | number; x: number; y: number };
type Point = { x: number; y: number };

const TAP_TIME = 250;
const TAP_SLOP = 10;
const DRAG_GAP = 250;
/** Movement below this is the jitter of a tap. */
const START_SLOP = 3;
const SWIPE = 30;
/** Enough once the fingers are gone: a quick flick ends before it gets far. */
const FLICK = 12;
const PINCH_START = 22;
const PINCH_STEP = 36;
/** How long a flicked page keeps rolling: the time to fall to about a third of its speed. */
const GLIDE = 325;

const round = (v: number) => Math.max(-2000, Math.min(2000, Math.round(v * 100) / 100));
const spread = (touches: Touch[]) =>
  Math.hypot(touches[0].x - touches[1].x, touches[0].y - touches[1].y);

/** Turns touches into pointer messages the way a laptop trackpad does: move, tap, two-finger
 *  tap, scroll with a glide, pinch, three- or four-finger swipe, and tap-then-hold to drag.
 *  Times are in milliseconds and must come from one clock. */
export class Trackpad {
  private last = new Map<Touch["id"], Touch>();
  private fingers = 0;
  private started = 0;
  private movedAt = 0;
  private travelled = 0;
  private tapped = -Infinity;
  private dragging = false;
  private armed = false;
  /** What two or more fingers turned out to be doing. */
  private mode?: "scroll" | "pinch" | "done";
  private sum: Point = { x: 0, y: 0 };
  private apart = 0;
  /** Finger speed in points per millisecond, smoothed. */
  private speed = 0;
  /** Scroll speed in pixels per millisecond. */
  private roll: Point = { x: 0, y: 0 };
  private gliding = false;
  private emit: (message: Message) => void;

  constructor(emit: (message: Message) => void) {
    this.emit = emit;
  }

  start(touches: Touch[], now: number) {
    this.gliding = false;
    if (this.last.size === 0) {
      this.fingers = 0;
      this.mode = undefined;
      this.started = now;
      this.travelled = 0;
      this.armed = touches.length === 1 && now - this.tapped < DRAG_GAP;
    }
    this.fingers = Math.max(this.fingers, touches.length);
    if (touches.length > 1) this.armed = false;
    // One swipe per touch, however the fingers land and lift.
    const swiping = this.fingers >= 3 && touches.length > 1;
    if (!swiping || this.mode !== "done") this.mode = undefined;
    if (!swiping || touches.length === 3) this.sum = { x: 0, y: 0 };
    this.roll = { x: 0, y: 0 };
    this.speed = 0;
    this.movedAt = now;
    if (touches.length === 2) this.apart = spread(touches);
    this.remember(touches);
  }

  moved(touches: Touch[], now: number) {
    let x = 0;
    let y = 0;
    let known = 0;
    for (const touch of touches) {
      const before = this.last.get(touch.id);
      if (!before) continue;
      x += touch.x - before.x;
      y += touch.y - before.y;
      known++;
    }
    this.remember(touches);
    if (!known) return;
    x /= known;
    y /= known;
    const length = Math.hypot(x, y);
    // Phones report touches at different rates, so judge speed by time and not per event.
    const gap = Math.max(4, Math.min(40, now - this.movedAt));
    this.movedAt = now;
    this.speed += (length / gap - this.speed) * 0.5;
    this.travelled += length;

    if (this.fingers === 1) {
      if (this.travelled < START_SLOP) return;
      if (this.armed) {
        this.armed = false;
        this.dragging = true;
        this.emit({ t: "hold", on: true });
      }
      // Slow strokes stay precise; quick ones cross the screen.
      const gain = 1.1 + Math.min(4.9, this.speed * 3.4);
      this.send("move", x * gain, y * gain);
    } else if (this.fingers === 2 && touches.length === 2) {
      this.two(touches, x, y, gap);
    } else if (this.fingers >= 3) {
      // Fingers rarely land or lift together, so count whichever are still moving.
      this.sum.x += x;
      this.sum.y += y;
      this.swipe(SWIPE);
    }
  }

  private swipe(least: number) {
    const { x, y } = this.sum;
    if (this.mode === "done" || Math.hypot(x, y) < least) return;
    this.mode = "done";
    const sideways = Math.abs(x) > Math.abs(y);
    this.emit({ t: "swipe", d: sideways ? (x < 0 ? "left" : "right") : y < 0 ? "up" : "down" });
  }

  private two(touches: Touch[], x: number, y: number, gap: number) {
    const change = spread(touches) - this.apart;
    if (!this.mode) {
      this.sum.x += x;
      this.sum.y += y;
      // A pinch changes the gap between the fingers more than it moves them.
      const slid = Math.hypot(this.sum.x, this.sum.y);
      if (Math.abs(change) > PINCH_START && Math.abs(change) > slid * 1.5) this.mode = "pinch";
      else if (slid > START_SLOP && slid > Math.abs(change)) this.mode = "scroll";
      else return;
    }
    if (this.mode === "pinch") {
      if (Math.abs(change) < PINCH_STEP) return;
      this.apart += Math.sign(change) * PINCH_STEP;
      this.emit({ t: "zoom", in: change > 0 });
      return;
    }
    // Keep a mostly straight stroke straight.
    if (Math.abs(y) > Math.abs(x) * 2) x = 0;
    else if (Math.abs(x) > Math.abs(y) * 2) y = 0;
    // The page follows the fingers.
    const gain = -(1.8 + Math.min(3.2, this.speed * 2.2));
    x *= gain;
    y *= gain;
    this.roll.x += (x / gap - this.roll.x) * 0.4;
    this.roll.y += (y / gap - this.roll.y) * 0.4;
    this.send("scroll", x, y);
  }

  /** `touches` are the fingers still down. */
  end(touches: Touch[], now: number, cancelled = false) {
    this.remember(touches);
    if (touches.length > 0) return;
    const tap = !cancelled && now - this.started < TAP_TIME && this.travelled < TAP_SLOP;
    if (this.dragging) {
      this.dragging = false;
      this.emit({ t: "hold", on: false });
    } else if (this.fingers >= 3) {
      // Also when the phone takes the touch away for its own three-finger gesture.
      this.swipe(FLICK);
    } else if (tap && this.fingers === 1) {
      this.emit({ t: "click", b: "left" });
      this.tapped = now;
    } else if (tap && this.fingers === 2 && this.mode !== "pinch") {
      this.emit({ t: "click", b: "right" });
    } else if (this.mode === "scroll" && !cancelled && now - this.movedAt < 90) {
      this.gliding = Math.hypot(this.roll.x, this.roll.y) > 0.25;
    }
    this.armed = false;
  }

  /** Rolls a flicked page on. Run once per frame with the time since the last one. */
  glide(elapsed: number) {
    if (!this.gliding) return;
    this.send("scroll", this.roll.x * elapsed, this.roll.y * elapsed);
    const keep = Math.exp(-elapsed / GLIDE);
    this.roll.x *= keep;
    this.roll.y *= keep;
    this.gliding = Math.hypot(this.roll.x, this.roll.y) > 0.03;
  }

  /** Stops a rolling page, so that it does not run on under a click or typing. */
  stop() {
    this.gliding = false;
  }

  private send(t: "move" | "scroll", x: number, y: number) {
    x = round(x);
    y = round(y);
    if (x || y) this.emit({ t, x, y });
  }

  private remember(touches: Touch[]) {
    this.last = new Map(touches.map((touch) => [touch.id, touch]));
  }
}
