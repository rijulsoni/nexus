// Runs the phone's link code against the real Rust service, with a recorder in place of
// the computer's pointer and keyboard. Usage: node scripts/check-link.mjs
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { Trackpad } from "../src/gestures.ts";
import { Link, parseCode } from "../src/link.ts";

// Gestures
const sent = [];
const pad = new Trackpad((message) => sent.push(message));
const at = (...points) => points.map(([x, y], id) => ({ id, x, y }));
const take = () => sent.splice(0);
const kinds = () => take().map((m) => m.t + (m.on ?? ""));
/** One finger going `length` to the right in `time`, reported every `step` milliseconds. */
const stroke = (start, length, time, step) => {
  pad.start(at([0, 0]), start);
  for (let t = step; t <= time; t += step) pad.moved(at([(length * t) / time, 0]), start + t);
  pad.end([], start + time + 300);
  return take().reduce((sum, m) => sum + m.x, 0);
};
pad.start(at([10, 10]), 0);
pad.end([], 80);
assert.deepEqual(take(), [{ t: "click", b: "left" }]);
pad.start(at([10, 10]), 150);
pad.moved(at([40, 10]), 170);
pad.end([], 900);
assert.deepEqual(kinds(), ["holdtrue", "move", "holdfalse"]);
pad.start(at([10, 10], [60, 10]), 7000);
pad.end(at([10, 10]), 7080);
pad.end([], 7090);
assert.deepEqual(take(), [{ t: "click", b: "right" }]);
// Fast strokes go further than slow ones, whatever rate the phone reports touches at.
const slow = stroke(10_000, 100, 1600, 16);
const fast = stroke(20_000, 100, 96, 16);
const smooth = stroke(30_000, 100, 96, 8);
assert.ok(slow > 100 && slow < 150, `slow ${slow}`);
assert.ok(fast > slow * 2.5, `fast ${fast}`);
assert.ok(Math.abs(smooth / fast - 1) < 0.2, `rates differ: ${smooth} and ${fast}`);
// A flick keeps rolling and slows down; a touch, or a pause before lifting, stops it.
const flick = (start, pause) => {
  pad.start(at([10, 200], [60, 200]), start);
  for (let i = 1; i <= 6; i++) pad.moved(at([10, 200 - i * 12], [60, 200 - i * 12]), start + i * 16);
  pad.end(at([10, 128]), start + 96 + pause);
  pad.end([], start + 100 + pause);
  const moves = take();
  assert.ok(moves.length && moves.every((m) => m.t === "scroll" && m.x === 0 && m.y > 0));
};
flick(40_000, 0);
let frames = 0;
while (frames < 1000 && (pad.glide(16), sent.length > frames)) frames++;
assert.ok(frames > 30 && frames < 300, `${frames} frames`);
const glide = take();
assert.ok(glide[0].y > glide.at(-1).y && glide.at(-1).y > 0);
flick(50_000, 0);
pad.start(at([10, 10]), 50_200);
pad.glide(16);
assert.deepEqual(take(), []);
pad.end([], 50_900);
flick(60_000, 300);
pad.glide(16);
assert.deepEqual(take(), []);
// Pinch and three-finger swipes
pad.start(at([100, 100], [140, 100]), 70_000);
for (let i = 1; i <= 10; i++) pad.moved(at([100 - i * 4, 100], [140 + i * 4, 100]), 70_000 + i * 16);
pad.end([], 70_300);
assert.deepEqual(take(), [{ t: "zoom", in: true }, { t: "zoom", in: true }]);
pad.start(at([50, 100], [100, 100], [150, 100]), 80_000);
for (let i = 1; i <= 10; i++)
  pad.moved(at([50 - i * 9, 100], [100 - i * 9, 100], [150 - i * 9, 100]), 80_000 + i * 16);
pad.end([], 80_300);
assert.deepEqual(take(), [{ t: "swipe", d: "left" }]);
// Real fingers land and lift one by one, flick quickly, and get cancelled by the phone.
const three = (dx, dy = 0) => [[50 + dx, 100 + dy], [100 + dx, 100 + dy], [150 + dx, 100 + dy]];
const swipes = () => take().filter((m) => m.t !== "scroll");
pad.start(at(...three(0).slice(0, 1)), 81_000);
pad.start(at(...three(0).slice(0, 2)), 81_012);
pad.start(at(...three(0)), 81_024);
pad.moved(at(...three(14)), 81_040);
pad.end(at(...three(14).slice(0, 2)), 81_044);
pad.moved(at(...three(40).slice(0, 2)), 81_060);
pad.moved(at(...three(90).slice(0, 1)), 81_076);
pad.end([], 81_080);
assert.deepEqual(swipes(), [{ t: "swipe", d: "right" }]);
pad.start(at(...three(0)), 82_000);
pad.moved(at(...three(-16)), 82_016);
pad.end([], 82_020);
assert.deepEqual(swipes(), [{ t: "swipe", d: "left" }]);
pad.start(at(...three(0)), 83_000);
pad.moved(at(...three(0, -18)), 83_016);
pad.end([], 83_020, true);
assert.deepEqual(swipes(), [{ t: "swipe", d: "up" }]);
// A finger that lands again halfway does not swipe twice, and resting fingers do nothing.
pad.start(at(...three(0)), 84_000);
pad.moved(at(...three(-40)), 84_050);
pad.end(at(...three(-40).slice(0, 2)), 84_060);
pad.start(at(...three(-40)), 84_070);
pad.moved(at(...three(-90)), 84_120);
pad.end([], 84_130);
assert.deepEqual(swipes(), [{ t: "swipe", d: "left" }]);
pad.start(at(...three(0)), 85_000);
pad.moved(at(...three(3)), 85_050);
pad.end([], 85_100);
assert.deepEqual(swipes(), []);

// Codes
assert.equal(parseCode("https://example.com"), undefined);
assert.equal(parseCode("nexus://phone?v=1&a=evil.example:1&k=" + "A".repeat(43)), undefined);

// The link itself
// Start the program itself: stopping `cargo run` would leave it behind.
const root = new URL("../../..", import.meta.url);
const built = spawnSync(
  "cargo",
  ["build", "-q", "-p", "nexus-phone", "--example", "recorder", "--message-format=json"],
  { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] },
);
const program = built.stdout
  .split("\n")
  .filter(Boolean)
  .map((text) => JSON.parse(text))
  .find((item) => item.target?.name === "recorder" && item.executable)?.executable;
assert.ok(program, "could not build the recorder");
const folder = mkdtempSync(join(tmpdir(), "nexus-check-"));
const server = spawn(program, [folder], { stdio: ["ignore", "pipe", "inherit"] });
process.on("exit", () => {
  server.kill();
  rmSync(folder, { recursive: true, force: true });
});
const lines = [];
const waiting = [];
createInterface({ input: server.stdout }).on("line", (line) => {
  const next = waiting.shift();
  if (next) next(line);
  else lines.push(line);
});
const line = () => (lines.length ? lines.shift() : new Promise((done) => waiting.push(done)));
const deadline = setTimeout(() => {
  console.error("timed out");
  process.exit(1);
}, 60_000);

const code = await line();
const target = parseCode(code);
assert.ok(target, code);
const open = (where, onReply = () => {}) => {
  let link;
  const state = new Promise((done) => {
    link = new Link(
      where,
      "Test phone",
      () => new Uint8Array(randomBytes(32)),
      (next) => (next.kind === "ready" || next.kind === "refused") && done(next),
      onReply,
    );
  });
  return { link, state };
};

const wrong = open({ ...target, secret: new Uint8Array(32) });
assert.deepEqual(await wrong.state, { kind: "refused" });

let replied;
const reply = new Promise((done) => (replied = done));
const phone = open(target, replied);
assert.deepEqual(await phone.state, { kind: "ready", computer: "Test computer" });
for (const message of [
  { t: "move", x: 3.25, y: -4 },
  { t: "text", s: "नमक 👋" },
  { t: "key", k: "enter" },
  { t: "setclip", s: "from the phone" },
  { t: "getclip" },
]) {
  assert.ok(phone.link.send(message));
}
assert.deepEqual(await reply, { t: "clip", s: "from the phone" });
assert.deepEqual(
  [await line(), await line(), await line(), await line()],
  [
    "Move { x: 3.25, y: -4.0 }",
    'Text { s: "नमक 👋" }',
    "Key { k: Enter }",
    'SetClip { s: "from the phone" }',
  ],
);
// Files: a large one arrives whole while the pointer keeps working, and stopping cleans up.
const body = new Uint8Array(randomBytes(5_000_001));
const source = { name: "clip.mov", size: body.length, read: async (from, n) => body.slice(from, from + n) };
const parts = [];
const sentFile = phone.link.sendFile(source, (part) => parts.push(part), () => false);
await assert.rejects(phone.link.sendFile(source, () => {}, () => false), /Another file/);
assert.ok(phone.link.send({ t: "click", b: "right" }));
assert.equal(await sentFile, "clip.mov");
assert.equal(await line(), "Click { b: Right }");
assert.ok(Buffer.from(body).equals(readFileSync(join(folder, "clip.mov"))));
assert.ok(parts.length > 100 && parts.every((part, i) => !i || part >= parts[i - 1]));
assert.equal(await phone.link.sendFile({ ...source, size: 0 }, () => {}, () => false), "clip 2.mov");
let pieces = 0;
await assert.rejects(phone.link.sendFile(source, () => {}, () => ++pieces > 20), /Stopped/);
const gone = { ...source, read: async () => { throw new Error("gone"); } };
await assert.rejects(phone.link.sendFile(gone, () => {}, () => false), /read the file/);
assert.equal(await phone.link.sendFile({ ...source, name: "last" }, () => {}, () => false), "last");
assert.deepEqual(readdirSync(folder).sort(), ["clip 2.mov", "clip.mov", "last"]);

// Long enough for several heartbeats: the connection must survive being idle.
await new Promise((done) => setTimeout(done, 7000));
assert.ok(phone.link.send({ t: "click", b: "left" }));
assert.equal(await line(), "Click { b: Left }");
phone.link.close();
assert.equal(phone.link.send({ t: "click", b: "left" }), false);
assert.equal(await line(), "release");
console.log("PASS: gestures, codes, encrypted link, wrong secret, files, idle, disconnect");
process.exit(0);
