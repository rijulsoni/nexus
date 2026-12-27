// Runs the phone's link code against the real Rust service, with a recorder in place of
// the computer's pointer and keyboard. Usage: node scripts/check-link.mjs
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createDecipheriv, randomBytes } from "node:crypto";
import { connect, createServer } from "node:net";
import { mkdtempSync, readFileSync, writeFileSync, readdirSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { Air } from "../src/air.ts";
import { Trackpad } from "../src/gestures.ts";
import { Link, parseCode } from "../src/link.ts";
import { safeFolders, safeName } from "../src/names.ts";
import { edits } from "../src/typing.ts";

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

// Air mouse: the same turn moves the pointer the same way however the phone is held.
const air = new Air((message) => sent.push(message));
const turn = (up, rate) => {
  for (let i = 0; i < 100; i++) air.gravity(up);
  air.press(0);
  air.turned(rate, 0.016, 50);
  assert.deepEqual(take(), [], "moved while the button was settling");
  air.turned(rate, 0.016, 500);
  air.release(600);
  const [move, ...rest] = take();
  assert.deepEqual(rest, []);
  // Adding zero turns -0 into 0.
  return [Math.sign(Math.round(move.x)) + 0, Math.sign(Math.round(move.y)) + 0];
};
const lying = { x: 0, y: 0, z: 1 };
const standing = { x: 0, y: 1, z: 0 };
assert.deepEqual(turn(lying, { x: 0, y: 0, z: 1 }), [-1, 0]);
assert.deepEqual(turn(lying, { x: 1, y: 0, z: 0 }), [0, -1]);
assert.deepEqual(turn(standing, { x: 0, y: -1, z: 0 }), [1, 0]);
assert.deepEqual(turn(standing, { x: -1, y: 0, z: 0 }), [0, 1]);
const tilted = { x: 0, y: Math.SQRT1_2, z: Math.SQRT1_2 };
assert.deepEqual(turn(tilted, { x: 0, y: 0.7, z: 0.7 }), [-1, 0]);
air.turned({ x: 1, y: 1, z: 1 }, 0.016, 900);
air.press(1000);
air.turned({ x: 0.01, y: 0, z: 0.01 }, 0.016, 1300);
air.release(1400);
assert.deepEqual(take(), []);
air.press(2000);
air.release(2100);
assert.deepEqual(take(), [{ t: "click", b: "left" }]);
air.press(3000);
air.cancel();
assert.deepEqual(take(), []);

// Live typing: replaying the edits must give the same text, as Backspace would leave it.
for (const [before, after, erase, add] of [
  ["", "h", 0, "h"],
  ["hel", "hello", 0, "lo"],
  ["teh", "the ", 2, "he "],
  ["hello", "", 5, ""],
  ["नमक", "नमकीन", 0, "ीन"],
  ["की", "क", 1, ""],
  ["ok 👍", "ok ", 1, ""],
  ["👨‍👩‍👧", "", 1, ""],
  ["👍🏽a", "👍a", 2, "👍a"],
  ["🇮🇳🇬🇧", "🇮🇳", 1, ""],
  ["❤️", "", 1, ""],
  ["same", "same", 0, ""],
])
  assert.deepEqual(edits(before, after), { erase, add }, `${before} to ${after}`);

// Names from the computer
for (const [given, safe] of [
  ["photo.jpg", "photo.jpg"],
  ["../../a.txt", "a.txt"],
  [".hidden", "hidden"],
  ["..", "file"],
  ["100% #1.pdf", "100_ _1.pdf"],
  ["invoice\u202efdp.exe", "invoicefdp.exe"],
  ["नमक 👋.png", "नमक 👋.png"],
  ["x".repeat(300) + ".jpeg", "x".repeat(60) + ".jpeg"],
])
  assert.equal(safeName(given), safe);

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
const server = spawn(program, [folder], { stdio: ["pipe", "pipe", "inherit"] });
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
const open = (where, onReply = () => {}, save, onPicture) => {
  let link;
  const state = new Promise((done) => {
    link = new Link(
      where,
      "Test phone",
      () => new Uint8Array(randomBytes(32)),
      (next) => (next.kind === "ready" || next.kind === "refused") && done(next),
      onReply,
      save,
      onPicture,
    );
  });
  return { link, state };
};

const wrong = open({ ...target, secret: new Uint8Array(32) });
assert.deepEqual(await wrong.state, { kind: "refused" });

// Wi-Fi that fails once during the greeting must not count as an expired code.
let dials = 0;
const [host, port] = target.address.split(":");
const shaky = createServer((near) => {
  const far = connect(Number(port), host);
  const breaks = ++dials === 1;
  let heard = 0;
  // The second thing the phone sends is its greeting.
  near.on("data", (data) => (breaks && ++heard > 1 ? near.destroy() : far.write(data)));
  far.on("data", (data) => near.destroyed || near.write(data));
  for (const [one, other] of [[near, far], [far, near]]) {
    one.on("error", () => {});
    one.on("close", () => other.destroy());
  }
});
await new Promise((done) => shaky.listen(0, "127.0.0.1", done));
const again = open({ ...target, address: `127.0.0.1:${shaky.address().port}` });
assert.equal((await again.state).kind, "ready");
assert.equal(dials, 2);
again.link.close();
assert.equal((await line()).toLowerCase(), "release");
shaky.close();

let replied;
let answered = () => {};
const sealed = [];
const reply = new Promise((done) => (replied = done));
/** What came from the computer: one entry per file, with its pieces and how it ended. */
const inbox = [];
let failNext = "";
let atFinish;
const phone = open(target, (answer) => (replied(answer), answered(answer)), async (name, size, more) => {
  if (failNext === "create") throw new Error("no space");
  const file = { name, size, ...more, pieces: [], end: "" };
  inbox.push(file);
  return {
    write: async (piece) => {
      await new Promise((done) => setTimeout(done, 1));
      if (failNext === "write") throw new Error("disk full");
      file.pieces.push(piece);
    },
    finish: async () => {
      if (atFinish) await atFinish();
      file.end = "finished";
    },
    cancel: () => (file.end = "cancelled"),
  };
}, (text) => sealed.push(text));
assert.deepEqual(await phone.state, { kind: "ready", computer: "Test computer", screen: true, power: true, files: true, find: true, hear: true });
for (const message of [
  { t: "move", x: 3.25, y: -4 },
  { t: "text", s: "नमक 👋" },
  { t: "key", k: "enter" },
  { t: "media", k: "louder" },
  { t: "power", w: "sleep" },
  { t: "setclip", s: "from the phone" },
  { t: "getclip" },
]) {
  assert.ok(phone.link.send(message));
}
assert.deepEqual(await reply, { t: "clip", s: "from the phone" });
assert.deepEqual(
  [await line(), await line(), await line(), await line(), await line(), await line()],
  [
    "Move { x: 3.25, y: -4.0 }",
    'Text { s: "नमक 👋" }',
    "Key { k: Enter }",
    "Media { k: Louder }",
    "Sleep",
    'SetClip { s: "from the phone" }',
  ],
);
// Text too long for one message arrives whole, with no emoji cut in half.
const long = "न" + "👋".repeat(20_000);
assert.ok(phone.link.send({ t: "text", s: long }));
let typed = "";
while (typed.length < long.length) typed += JSON.parse(/^Text \{ s: (".*") \}$/.exec(await line())[1]);
assert.ok(typed === long);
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

// The other way: files from the computer, while the pointer keeps working.
const order = (path) => server.stdin.write(path + "\n");
const outgoing = join(folder, "clip.mov");
order(outgoing);
assert.ok(phone.link.send({ t: "click", b: "right" }));
assert.deepEqual([await line(), await line()].sort(), ["Click { b: Right }", "sent clip.mov: None"]);
assert.equal(inbox[0].end, "finished");
assert.ok(Buffer.concat(inbox[0].pieces).equals(Buffer.from(body)));
writeFileSync(join(folder, "empty.txt"), "");
order(join(folder, "empty.txt"));
assert.equal(await line(), "sent empty.txt: None");
assert.deepEqual([inbox[1].size, inbox[1].end], [0, "finished"]);
for (const [when, why] of [["create", "no space"], ["write", "disk full"]]) {
  failNext = when;
  order(outgoing);
  assert.equal(await line(), `sent clip.mov: Some("${why}")`);
}
failNext = "";
assert.equal(inbox[2].end, "cancelled");
const some = async (count) => {
  while ((inbox[count]?.pieces.length ?? 0) < 8) await new Promise((done) => setTimeout(done, 1));
};
order(outgoing);
await some(3);
phone.link.refuseFile();
assert.equal(await line(), 'sent clip.mov: Some("stopped on the phone")');
order(outgoing);
await some(4);
order("");
assert.equal(await line(), 'sent clip.mov: Some("stopped")');
order(outgoing);
assert.equal(await line(), "sent clip.mov: None");
assert.deepEqual(inbox.slice(3).map((file) => file.end), ["cancelled", "cancelled", "finished"]);
assert.ok(Buffer.concat(inbox[5].pieces).equals(Buffer.from(body)));
// Stopping while the last step runs comes too late: a file that is offered is never deleted.
atFinish = async () => {
  phone.link.refuseFile();
  await new Promise((done) => setTimeout(done, 5));
};
order(outgoing);
assert.equal(await line(), 'sent clip.mov: Some("stopped on the phone")');
await new Promise((done) => setTimeout(done, 50));
assert.equal(inbox[6].end, "finished");
atFinish = undefined;

// Looking through the folders, and bringing a file from there.
const ask = async (message) => {
  const come = new Promise((done) => (answered = done));
  assert.ok(phone.link.send(message));
  return come;
};
const start = await ask({ t: "look", p: "", n: "", from: 0 });
assert.deepEqual([start.t, start.folder, start.more, start.entries.length], ["folder", "", false, 1]);
assert.deepEqual([start.entries[0].n, start.entries[0].s], ["Downloads", undefined]);
const home = await ask({ t: "look", p: start.entries[0].p, n: "", from: 0 });
assert.deepEqual([home.parent, home.entries.map((item) => item.n)], ["", ["clip 2.mov", "clip.mov", "empty.txt", "last"]]);
assert.deepEqual([home.entries[1].s, home.entries[1].p], [body.length, undefined]);
assert.equal((await ask({ t: "look", p: home.folder, n: "nowhere", from: 0 })).t, "nofolder");
const many = join(folder, "many");
mkdirSync(many);
for (let i = 0; i < 1500; i++) writeFileSync(join(many, `${String(i).padStart(4, "0")} a rather long name for a file.txt`), "");
let entries = [];
for (let more = true, pages = 0; more; pages++) {
  const page = await ask({ t: "look", p: home.folder, n: "many", from: entries.length });
  assert.equal(page.parent, home.folder);
  entries = [...entries, ...page.entries];
  more = page.more;
  assert.equal(more, pages === 0 || entries.length < 1500);
}
assert.deepEqual([entries.length, new Set(entries.map((item) => item.n)).size], [1500, 1500]);
rmSync(many, { recursive: true });
assert.ok(phone.link.send({ t: "take", p: home.folder, n: "clip.mov" }));
assert.equal(await line(), "sent clip.mov: None");
assert.ok(Buffer.concat(inbox.at(-1).pieces).equals(Buffer.from(body)));
const missing = await ask({ t: "take", p: home.folder, n: "nowhere.txt" });
console.log("missing file:", missing);
assert.equal(missing.t, "error");
assert.match(await line(), /^sent nowhere.txt: Some/);

// A search looks inside folders too, and a whole folder brings its folders along.
mkdirSync(join(folder, "Trip", "Day 1"), { recursive: true });
for (const name of ["Trip/plan.txt", "Trip/Day 1/a.jpg", "Trip/Day 1/b.jpg"]) writeFileSync(join(folder, name), name);
const hits = await ask({ t: "find", p: home.folder, s: "PLAN" });
assert.deepEqual([hits.t, hits.words, hits.more, hits.entries.map((item) => item.n)], ["found", "PLAN", false, ["plan.txt"]]);
const before = inbox.length;
assert.ok(phone.link.send({ t: "take", p: hits.entries[0].p, n: "" }));
assert.equal(await line(), "sent plan.txt: None");
assert.ok(phone.link.send({ t: "take", p: home.folder, n: "Trip" }));
while (!inbox[before + 3]?.end) await new Promise((done) => setTimeout(done, 2));
assert.deepEqual(
  inbox.slice(before).map((file) => [file.name, file.within, file.left, file.end]),
  [["plan.txt", "", 0, "finished"], ["a.jpg", "Trip/Day 1", 2, "finished"], ["b.jpg", "Trip/Day 1", 1, "finished"], ["plan.txt", "Trip", 0, "finished"]],
);
// The recorder may miss some that end quickly, so what it says about them is left out.
await new Promise((done) => setTimeout(done, 100));
lines.length = 0;
// Stopping leaves out all that would follow.
for (let i = 0; i < 3; i++) assert.ok(phone.link.send({ t: "take", p: home.folder, n: "clip.mov" }));
await some(before + 4);
assert.ok(phone.link.send({ t: "untake" }));
phone.link.refuseFile();
assert.equal(await line(), 'sent clip.mov: Some("stopped on the phone")');
await new Promise((done) => setTimeout(done, 100));
assert.equal(inbox.length, before + 5);
rmSync(join(folder, "Trip"), { recursive: true });
assert.deepEqual(safeFolders("Trip/../a:b//\u202eDay 1"), ["Trip", "file", "a_b", "Day 1"]);

// The screen: pictures arrive whole and in order, no more than three without an answer, and
// input goes on meanwhile.
const begun = new Promise((done) => (answered = done));
assert.ok(phone.link.send({ t: "screen", w: 1080, h: 1500 }));
const { k, n: displays } = await begun;
const key = Buffer.from(k, "base64");
assert.equal(displays, 2);
assert.equal(await line(), "room 1080 1500 on 0");
let count = 0;
const shown = [];
const heard = [];
let part = [];
const unseal = () => {
  while (sealed.length) {
    const nonce = Buffer.alloc(12);
    nonce.writeUInt32BE(count++, 8);
    const bytes = Buffer.from(sealed.shift(), "base64");
    const open = createDecipheriv("aes-256-gcm", key, nonce).setAuthTag(bytes.subarray(-16));
    const plain = Buffer.concat([open.update(bytes.subarray(0, -16)), open.final()]);
    if (plain[0] === 4) {
      heard.push(plain.subarray(1));
      continue;
    }
    part.push(plain.subarray(1));
    if (!(plain[0] & 2)) continue;
    shown.push({ whole: !!(plain[0] & 1), data: Buffer.concat(part) });
    part = [];
  }
};
const pictures = async (wanted) => {
  while (unseal(), shown.length < wanted) await new Promise((done) => setTimeout(done, 2));
};
await pictures(3);
assert.ok(phone.link.send({ t: "point", x: 0.25, y: 1 }));
assert.equal(await line(), "Point { x: 0.25, y: 1.0, d: 0 }");
assert.ok(phone.link.send({ t: "point", x: 0.25, y: 1, d: 1 }));
assert.equal(await line(), "Point { x: 0.25, y: 1.0, d: 1 }");
await new Promise((done) => setTimeout(done, 100));
unseal();
assert.equal(shown.length, 3);
// Sound comes once it is asked for, also while pictures wait.
assert.equal(heard.length, 0);
assert.ok(phone.link.send({ t: "hear", on: true }));
while (unseal(), heard.length < 5) await new Promise((done) => setTimeout(done, 5));
assert.ok(heard.every((piece) => piece.length === 3840) && shown.length === 3);
for (let i = 4; i <= 50; i++) {
  assert.ok(phone.link.send({ t: "seen" }));
  await pictures(i);
}
assert.deepEqual([shown[0].whole, shown[0].data.length, shown[1].whole], [true, 200_000, false]);
assert.ok(shown.slice(0, 50).every(({ data }, i) => data.every((byte, at) => byte === (at + i) % 251)));
assert.ok(phone.link.send({ t: "room", w: 2400, h: 1080, d: 1 }));
assert.equal(await line(), "room 2400 1080 on 1");
assert.ok(phone.link.send({ t: "screenoff" }));
assert.equal(await line(), "looked away");

// Long enough for several heartbeats: the connection must survive being idle.
await new Promise((done) => setTimeout(done, 7000));
assert.ok(phone.link.send({ t: "click", b: "left" }));
assert.equal(await line(), "Click { b: Left }");
phone.link.close();
assert.equal(phone.link.send({ t: "click", b: "left" }), false);
assert.equal(await line(), "release");
console.log("PASS: gestures, air mouse, typing, codes, encrypted link, wrong secret, files both ways, folders, search, screen, sound, idle, disconnect");
process.exit(0);
