// Sample data for working on the UI in a browser. Never included in a production build.
import type { Quality, Room } from "./api";
const hex = (seed: number) => {
  let state = seed * 7919;
  return Array.from({ length: 64 }, () => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return "0123456789ABCDEF"[Math.floor(state / 65536) % 16];
  }).join("");
};
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const empty = new URLSearchParams(location.search).has("empty");

let name = "Preview Mac";
let mine: string | null = empty ? null : hex(5);
let peers = empty ? [] : [hex(11)];
let visible = false;
let listening = false;
let links: Record<string, unknown> = {};
// ?version=older, newer or silent, and ?there=mac for a Mac at the other end.
const there = new URLSearchParams(location.search);
// ?battery=15 is nearly empty.
const battery = { percent: Number(there.get("battery") ?? 82), plugged: !there.has("battery") };
// Sample history, from now back to two days ago.
const ago = (minutes: number, kind: string, names?: string[], count = names?.length) => ({ at: Math.floor(Date.now() / 1000) - minutes * 60, peer: hex(11), name: "Old name", kind, names, count });
const byPhone = (minutes: number, kind: string, names?: string[]) => ({ ...ago(minutes, kind, names), peer: "phone:Pixel 9", name: "Pixel 9" });
let past = empty ? [] : [byPhone(0, "unwatched"), byPhone(0, "got", ["IMG_2041.jpg"]), byPhone(0, "watching"), byPhone(1, "connected"), ago(1, "seeing"), ago(1, "ended"), ago(9, "took", ["Invoices 2026", "A very long name of a presentation that does not fit into one line of this window at all, really.pptx"], 7), ago(12, "looked"), ago(20, "watching"), ago(21, "connected"), ago(1500, "disconnected"), ago(1510, "got", ["Plan.pdf"]), ago(2900, "restarted")];
const about = { battery, version: there.get("version"), system: there.get("version") === "silent" ? null : (there.get("there") ?? "windows") };
let allowed = 0;
let phone: { kind: string; limited?: boolean; split?: boolean; link?: string; phone?: string | null; watching?: boolean; received?: string | null; sending?: object | null; sent?: object | null } = { kind: "off" };
// Sample control: the other computer agrees after a moment. ?asked opens with its question.
let control: { supported: boolean; asked: object | null; hosted: string | null; watched: boolean; only?: boolean; wants?: boolean; outgoing: object | null; note: object | null } = {
  supported: true, asked: new URLSearchParams(location.search).has("asked") ? { id: 1, peer: hex(11), screen: new URLSearchParams(location.search).get("asked") === "screen" } : null, hosted: null, watched: false, outgoing: null, note: null,
};
// Sample copied text: macOS asks until settings were opened, the other computer joins later.
let clip = { supported: true, on: false, blocked: "asks" as string | null, partners: [] as string[] };
let unattended: string[] = [];
let itself = false;
// ?pc is a PC without the driver for an extra display, here and at the other end.
let driver = new URLSearchParams(location.search).has("pc") ? false : null as boolean | null;
// Sample files. ?files opens with an offer.
const offered = { id: 1, peer: hex(11), names: ["Trip (folder)", "Plan.pdf"], more: 0, count: 42, size: 7_340_032 };
let files: Record<string, unknown> = {
  asked: new URLSearchParams(location.search).has("files") ? offered : null, incoming: null, outgoing: null, ended: null,
};
function moveFiles(way: "incoming" | "outgoing", peer: unknown) {
  files = { ...files, asked: null, ended: null, [way]: { peer, name: way === "outgoing" ? null : "Plan.pdf", percent: 0, waiting: 1 } };
  setTimeout(() => files[way] && (files = { ...files, [way]: { peer, name: "Plan.pdf", percent: 45, waiting: 1 } }), 1000);
  // ?break loses the connection on the way.
  const broken = new URLSearchParams(location.search).has("break");
  if (broken) setTimeout(() => files[way] && (files = { ...files, [way]: { peer, name: "Plan.pdf", percent: 45, waiting: 1, paused: true } }), 2000);
  setTimeout(() => files[way] && (files = { ...files, [way]: null, ended: { peer, incoming: way === "incoming", count: 2, error: null } }), broken ? 6000 : 4000);
}
let answer: ((ok: boolean) => void) | undefined;
let cancel: (() => void) | undefined;

// Two microphones, or one with ?onemic.
const mics = [{ id: "built-in", name: "MacBook Air Microphone" }, { id: "usb", name: "USB Headset with a rather long name of its own" }].slice(0, new URLSearchParams(location.search).has("onemic") ? 1 : 2);
// ?mic opens with the microphone of the other computer. The cable is there once its page was opened.
let mic = { supported: true, outgoing: null as unknown, incoming: new URLSearchParams(location.search).has("mic") ? hex(11) : null, way: "off", note: null as object | null };
let cable = false;
// ?cameras has several to choose from.
const cameras = ["FaceTime HD Camera", "Logitech BRIO", "OBS Virtual Camera"].map((name, id) => ({ id: String(id), name }));
if (!new URLSearchParams(location.search).has("cameras")) cameras.length = 1;

// ?camera opens with the camera of the other computer.
let camera_ = { supported: true, outgoing: null as unknown, incoming: new URLSearchParams(location.search).has("camera") ? hex(11) : null, webcam_supported: true, webcam: false, webcam_name: "OBS Virtual Camera", note: null as object | null };
// OBS is there once its page was opened.
let obs = false;
export const camera = (onPicture: (message: Uint8Array) => Promise<boolean>) => draw(onPicture, 720, () => camera_.incoming !== null);

/** The second window, with ?second. */
if (new URLSearchParams(location.search).has("second")) control = { ...control, outgoing: { peer: hex(11), granted: true, driving: true, screen: true, displays: 2, extra: true } };
export async function more(room: Room, quality: Quality, onPicture: (message: Uint8Array) => Promise<boolean>) {
  ((window as unknown as { starts?: unknown[] }).starts ??= []).push([...room, quality]);
  await draw(onPicture, 720, () => control.outgoing !== null);
}

/** A drawn screen, encoded by the browser. It agrees after a moment. */
export async function screen(peer: string, room: Room, quality: Quality, quiet: boolean, onPicture: (message: Uint8Array) => Promise<boolean>) {
  ((window as unknown as { starts?: unknown[] }).starts ??= []).push([...room, quality, quiet]);
  control = { ...control, note: null, outgoing: { peer, granted: false, driving: false, screen: true } };
  await wait(1500);
  if (!control.outgoing) return;
  const only = new URLSearchParams(location.search).has("watching");
  control = { ...control, outgoing: { peer, granted: true, driving: true, screen: true, displays: new URLSearchParams(location.search).has("single") ? 1 : 2, extra: driver !== false && !only, watching: only, letters: there.get("version") !== "silent" } };
  // ?watching is a computer that only lets itself be seen. Its pointer goes round.
  let turn = 0;
  const round = only ? setInterval(() => {
    const message = new Uint8Array(5);
    message[0] = 3;
    const place = new DataView(message.buffer, 1);
    place.setUint16(0, 32767 + Math.cos((turn += 0.05)) * 9000);
    place.setUint16(2, 32767 + Math.sin(turn) * 15000);
    void onPicture(message);
  }, 20) : undefined;
  // A quiet hum, ten milliseconds at a time.
  const hum = setInterval(() => {
    const message = new Uint8Array(1 + 480 * 4);
    message[0] = 2;
    const values = new DataView(message.buffer, 1);
    for (let at = 0; at < 960; at++) values.setInt16(at * 2, Math.sin((Math.floor(at / 2) / 480) * 2 * Math.PI * 2) * 300, true);
    void onPicture(message);
  }, 10);
  // Loses the connection for three seconds, when called from the console.
  (window as unknown as { drop: () => void }).drop = () => {
    control = { ...control, outgoing: null, note: { peer, text: "timed out", passing: "lost" } };
    links[peer] = { kind: "waiting", reason: "the other computer did not answer", retry: 1 };
    setTimeout(() => (links[peer] = { kind: "connected", rtt: 1.234, ...about }), 3000);
  };
  await draw(onPicture, 800, () => control.outgoing !== null);
  clearInterval(hum);
  clearInterval(round);
}
async function draw(onPicture: (message: Uint8Array) => Promise<boolean>, height: number, on: () => boolean) {
  const canvas = new OffscreenCanvas(1280, height);
  const paint = canvas.getContext("2d")!;
  const encoder = new VideoEncoder({
    output: (chunk) => {
      const message = new Uint8Array(chunk.byteLength + 1);
      message[0] = chunk.type === "key" ? 1 : 0;
      chunk.copyTo(message.subarray(1));
      void onPicture(message);
    },
    error: console.error,
  });
  encoder.configure({ codec: "avc1.420028", width: 1280, height, latencyMode: "realtime", avc: { format: "annexb" } });
  for (let index = 0; on(); index++) {
    paint.fillStyle = "#24485a";
    paint.fillRect(0, 0, 1280, height);
    paint.fillStyle = "#fff";
    paint.fillRect(200, 150, 640, 420);
    paint.fillStyle = "#15212b";
    paint.font = "32px sans-serif";
    paint.fillText(`Sample screen ${index}`, 240, 220);
    const frame = new VideoFrame(canvas, { timestamp: index * 33333 });
    encoder.encode(frame);
    frame.close();
    await wait(33);
  }
  encoder.close();
}

let prefs = { notify: true, idle: 0, copies: there.has("copies"), shortcut: 0 };
let plans: { id: number; peer: unknown; what: unknown; left: number | null; failed: string | null }[] = [];
// ?copies keeps them already.
let running = [
  { id: 11, name: "Google Chrome", processor: 31, memory: 2.4 * 1024 ** 3, stuck: false },
  { id: 12, name: "Word", processor: 0, memory: 412 * 1024 ** 2, stuck: false },
  { id: 13, name: "Photos of the family, sorted by a program with a long name", processor: 4, memory: 180 * 1024 ** 2, stuck: true },
];
let copied = ["https://example.com/plan?id=7", "Flat 4, 12 Long Street\nSample Town", "x".repeat(300)].map((text, id) => ({ id, text, more: text.length === 300 }));
let typing: ReturnType<typeof setTimeout> | undefined;
// Sample messages. ?message opens with one, and the other side answers everything.
let messages: { id: number; peer: string; mine: boolean; text: string; at: number }[] = [];
const say = (peer: unknown, mine: boolean, text: string) => void (messages = [...messages, { id: messages.length + 1, peer: String(peer), mine, text, at: Math.floor(Date.now() / 1000) }]);
if (there.has("message")) say(hex(11), false, "Please look at https://example.com/plan?id=7. Is it right?");
// A sample folder. ?held has many deleted files.
let same: Record<string, unknown>[] = there.has("held") ? [{ peer: hex(11), folder: "/Users/sam/Documents/Work", count: 60, state: "same", name: null, left: 0, held: 42, skipped: 0, problem: null }] : [];

let wishes = 0;
// ?wants is a computer that watches this one and asks for more after a moment.
if (there.has("wants")) {
  control = { ...control, hosted: hex(11), watched: true, only: true };
  setTimeout(() => (control = { ...control, wants: true }), 1500);
}
// What was changed in the sample folders: new ones, new names and what is in the Trash.
const made: Record<string, string[]> = {};
const renamed: Record<string, string> = {};
const gone = new Set<string>();
function changeFiles(command: string, args: Record<string, unknown>) {
  const name = String(args.name).trim();
  if (name.includes("/")) throw "this cannot be a name. Leave out / \\ : * ? \" < > | and a dot at either end";
  if (command === "files_folder") (made[String(args.within)] ??= []).push(name);
  if (command === "files_rename") renamed[String(args.path)] = name;
  if (command === "files_trash") for (const path of args.paths as string[]) gone.add(path);
}
function changed<T extends { name: string; path: string }>(folder: string, entries: T[]) {
  const more = (made[folder] ?? []).map((name) => ({ ...entries[0], name, path: `${folder}/${name}`, folder: true, size: 0 }));
  return [...more, ...entries].filter((entry) => !gone.has(entry.path)).map((entry) => ({ ...entry, name: renamed[entry.path] ?? entry.name }));
}
/** A text, a picture for .pptx, and nothing for the first note. */
function peekAt(path: string) {
  const [width, height] = path.endsWith(".pptx") ? [320, 180] : [0, 0];
  const text = width || path.endsWith("Notes 1.txt") ? "" : "Dear Sam,\n\nthis is how the note begins.\n".repeat(20);
  const all = new Uint8Array(8 + width * height * 4 + text.length);
  new DataView(all.buffer).setUint32(0, width);
  new DataView(all.buffer).setUint32(4, height);
  for (let at = 0; at < width * height; at++) all.set([at % width, 120, 200 - Math.floor(at / width), 255], 8 + at * 4);
  all.set(new TextEncoder().encode(text), 8 + width * height * 4);
  return all.buffer;
}

export async function call(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
  await wait(command === "screen_input" ? 0 : 120);
  switch (command) {
    case "mic_status":
      return { ...mic };
    case "mic_list":
      return mics;
    case "history":
      return [...past];
    case "history_clear":
      past = [];
      return;
    case "wake":
      (window as unknown as { wakes: unknown[] }).wakes = [args.cards];
      return;
    case "mic_start":
      (window as unknown as { clean: unknown }).clean = args.clean;
      mic = { ...mic, outgoing: args.fingerprint, note: null };
      return;
    case "mic_stop":
      mic = { ...mic, outgoing: null };
      return;
    case "mic_decline":
      mic = { ...mic, incoming: null, way: "off" };
      return;
    case "mic_use":
      if (args.way === "cable" && !cable) return null;
      mic = { ...mic, way: args.way as string };
      return args.way === "cable" ? "CABLE Output" : null;
    case "mic_cable_page":
      cable = true;
      return;
    case "camera_status":
      return { ...camera_ };
    case "camera_list":
      return cameras;
    case "camera_start":
      camera_ = { ...camera_, outgoing: args.fingerprint, note: null };
      return;
    case "camera_stop":
      camera_ = { ...camera_, outgoing: null };
      return;
    case "camera_decline":
      camera_ = { ...camera_, incoming: null, webcam: false };
      return;
    case "camera_webcam":
      if (args.on && !obs) return false;
      camera_ = { ...camera_, webcam: args.on as boolean };
      return true;
    case "camera_obs_page":
      obs = true;
      return;
    case "status":
      return {
        name,
        platform: "macos / aarch64",
        ip: "192.0.2.10",
        visible,
        sessionPort: listening ? 49048 : null,
        version: "0.1.0",
        permissions: [
          ["Input monitoring", "not granted"],
          ["Input posting", "granted"],
          ["Screen capture", "not checked"],
        ],
      };
    case "identity":
      if (args.create) mine = hex(5);
      return mine;
    case "set_name":
      name = String(args.name);
      return;
    case "peers":
      return [...peers];
    case "revoke":
      peers = peers.filter((peer) => peer !== args.fingerprint);
      delete links[String(args.fingerprint)];
      return;
    case "set_visible":
      visible = Boolean(args.on);
      return;
    case "set_listening":
      if (args.on && !peers.length) throw "no trusted peers; import a certificate first";
      listening = Boolean(args.on);
      return;
    case "discover":
      await wait(1200);
      return empty ? [] : [{ name: "Sample Laptop", address: "192.0.2.24" }];
    case "connect": {
      // Sample addresses: .99 is unreachable, .98 has removed trust.
      const peer = String(args.fingerprint);
      links[peer] = { kind: "connecting" };
      setTimeout(() => {
        if (!links[peer]) return;
        const address = String(args.address);
        links[peer] = address.endsWith(".99")
          ? { kind: "waiting", reason: "the other computer did not answer", retry: 4 }
          : address.endsWith(".98")
            ? { kind: "ended", reason: "the other computer no longer trusts this one" }
            : { kind: "connected", rtt: 1.234, ...about, cards: ["a8:01:02:03:04:05"], ...(address.endsWith(".97") && { moved: { from: address, to: "192.168.1.42" } }) };
      }, 600);
      return;
    }
    case "disconnect":
      delete links[String(args.fingerprint)];
      return;
    case "links":
      return { ...links };
    case "set_names":
      return;
    case "control_status":
      return { ...control };
    case "control_start": {
      if (!allowed || Date.now() < allowed) return { limited: false, split: true };
      const peer = args.fingerprint;
      control = { ...control, note: null, outgoing: { peer, granted: false, driving: false } };
      setTimeout(() => {
        if (!control.outgoing) return;
        control = { ...control, outgoing: { peer, granted: true, driving: true } };
        if (new URLSearchParams(location.search).has("edge")) {
          // Comes back over the edge and stays ready.
          setTimeout(() => (control = { ...control, outgoing: { peer, granted: true, driving: false } }), 3000);
          return;
        }
        setTimeout(() => (control = { ...control, outgoing: null, note: { peer, text: "control returned to this computer" } }), 3000);
      }, 2500);
      return null;
    }
    case "screen_open":
      ((window as unknown as { opened?: unknown[] }).opened ??= []).push(localStorage.getItem("nexus.second"));
      control = { ...control, outgoing: control.outgoing && { ...control.outgoing, second: true } };
      return;
    case "screen_input":
      ((window as unknown as { inputs?: unknown[] }).inputs ??= []).push(...(args.inputs as unknown[]));
      return;
    case "screen_room":
      ((window as unknown as { rooms?: unknown[] }).rooms ??= []).push([...(args.room as Room), args.quality, args.quiet]);
      return;
    case "full_screen":
    case "open_screen_settings":
      return;
    case "control_leave":
      control = { ...control, outgoing: null };
      return;
    case "control_answer":
      if (args.allow && (!allowed || Date.now() < allowed)) return { limited: false, split: true };
      control = { ...control, asked: null, hosted: args.allow ? hex(11) : null, watched: true, only: Boolean(args.watch) };
      return null;
    case "control_change":
      if (args.control && (!allowed || Date.now() < allowed)) return { limited: false, split: true };
      control = { ...control, only: !args.control, wants: false };
      return null;
    case "control_wish":
      // The first time it says no, then yes.
      control = { ...control, outgoing: { ...control.outgoing, wishing: true } };
      setTimeout(() => (control = { ...control, outgoing: control.outgoing && { ...control.outgoing, wishing: false, watching: wishes++ === 0 } }), 2000);
      return;
    case "theme_set":
      (window as unknown as { frame: unknown }).frame = args.theme;
      return;
    case "latest":
      // ?release=0.2.0 is a new one. Without it there is none, and with fail no network.
      if (there.get("release") === "fail") throw "no network";
      ((window as unknown as { asks: number }).asks ??= 0), (window as unknown as { asks: number }).asks++;
      return there.get("release");
    case "speed_test":
      await wait(1500);
      // ?slow is weak Wi-Fi.
      return there.has("slow") ? { up: 6.4, down: 8.1, quiet: 9, busy: 160, lost: 0.05 } : { up: 412, down: 388, quiet: 2.4, busy: 14, lost: 0 };
    case "files_folder":
    case "files_rename":
    case "files_trash":
      return changeFiles(command, args);
    case "files_peek":
      return peekAt(String(args.path));
    case "control_stop":
      control = { ...control, hosted: null };
      return;
    case "unattended":
      return [...unattended];
    case "unattended_set":
      if (args.on && (!allowed || Date.now() < allowed)) return { limited: false, split: true };
      unattended = unattended.filter((peer) => peer !== args.fingerprint);
      if (args.on) {
        unattended.push(String(args.fingerprint));
        listening = true;
      }
      return null;
    case "files_status":
      return { ...files };
    case "files_aim":
      // window.dropFiles() stands for dropping files on the window.
      Object.assign(window, {
        dropFiles: () => {
          if (args.fingerprint) moveFiles("outgoing", args.fingerprint);
          window.dispatchEvent(new CustomEvent("dragged", { detail: { over: false, sent: true, error: null } }));
        },
      });
      return;
    case "files_send":
      return moveFiles("outgoing", args.fingerprint);
    case "files_put":
      ((window as unknown as { put?: unknown[] }).put ??= []).push(args.folder);
      await new Promise((done) => setTimeout(done, 150));
      moveFiles("outgoing", args.fingerprint);
      return true;
    case "screenshot_save":
    case "recording_add":
      ((window as unknown as { saved?: unknown[] }).saved ??= []).push(args.bytes);
      return;
    case "recording_start":
    case "recording_end":
    case "record_show":
      return;
    case "screen_hide":
    case "power_ask":
      await new Promise((done) => setTimeout(done, 300));
      if (new URLSearchParams(location.search).has("forbidden")) throw "not allowed there";
      return;
    case "files_look": {
      await new Promise((done) => setTimeout(done, 150));
      // ?forbidden is a computer that does not let this one look.
      if (new URLSearchParams(location.search).has("forbidden")) throw "not allowed there";
      const folder = String(args.folder);
      const inside = (name: string, size?: number) => ({ name, path: `${folder}/${name}`, folder: size === undefined, size: size ?? 0, changed: 1766400000 });
      if (!folder) return { folder, parent: "", more: false, entries: ["Desktop", "Documents", "Downloads", "Home"].map((name) => ({ ...inside(name), path: `/Users/sam/${name}`, changed: 0 })) };
      if (folder.endsWith("Empty")) return { folder, parent: folder.slice(0, folder.lastIndexOf("/")), more: false, entries: [] };
      return { folder, parent: folder.split("/").length > 4 ? folder.slice(0, folder.lastIndexOf("/")) : "", more: false, entries: changed(folder, [inside("Empty"), inside("Invoices 2026"), inside("A very long name of a presentation that does not fit into one line.pptx", 48_200_000), ...Array.from({ length: 14 }, (_, at) => inside(`Notes ${at + 1}.txt`, 950 * (at + 1)))]) };
    }
    case "files_search": {
      await wait(400);
      if (there.has("forbidden")) throw "not allowed there";
      const words = String(args.words);
      if (words === "nothing") return { folder: "", parent: "", more: false, entries: [] };
      const at = ["/Users/sam/Documents/Invoices 2026", "/Users/sam/Desktop"];
      return { folder: "", parent: "", more: words === "many", entries: [{ name: `${words} May`, path: `${at[0]}/${words} May`, folder: true, size: 0, changed: 1766400000 }, ...at.map((folder, index) => ({ name: `${words} ${index + 1}.pdf`, path: `${folder}/${words} ${index + 1}.pdf`, folder: false, size: 84_000, changed: 1766400000 }))] };
    }
    case "programs":
      await wait(700);
      if (there.has("forbidden")) throw "not allowed there";
      if (there.get("version") === "silent") throw "that computer has an older version of NEXUS";
      return running.map((one) => ({ ...one }));
    case "program_close": {
      const which = running.find((one) => one.id === args.id && one.name === args.name);
      if (!which) throw "that program is not open any more";
      // Word asks about unsaved work first.
      if (args.force || which.name !== "Word") running = running.filter((one) => one !== which);
      return;
    }
    case "health":
      await wait(700);
      if (there.get("version") === "silent") throw "that computer has an older version of NEXUS";
      // ?slow is a busy one.
      return { processor: there.has("slow") ? 97 : 12, memory_used: 6.4 * 1024 ** 3, memory: 16 * 1024 ** 3, disk_free: 214 * 1024 ** 3, disk: 477 * 1024 ** 3 };
    case "later_status":
      return [...plans];
    case "later_set": {
      if (there.has("forbidden")) await wait(100);
      const failed = there.has("forbidden") ? "not allowed there" : null;
      plans = [...plans.filter((plan) => plan.peer !== args.fingerprint), { id: Date.now(), peer: args.fingerprint, what: args.what, left: args.seconds as number | null, failed }];
      return;
    }
    case "later_cancel":
      plans = plans.filter((plan) => plan.id !== args.id);
      return;
    case "copies":
      return [...copied];
    case "copies_clear":
      copied = [];
      return;
    case "copies_use":
      copied = [...copied.filter((copy) => copy.id === args.id), ...copied.filter((copy) => copy.id !== args.id)];
      return;
    case "screen_type":
      control = { ...control, outgoing: { ...control.outgoing, typing: true } };
      return new Promise((done) => {
        const end = (all: boolean) => {
          clearTimeout(typing);
          if (control.outgoing) control = { ...control, outgoing: { ...control.outgoing, typing: false } };
          done(all);
        };
        typing = setTimeout(() => end(true), 3000);
        Object.assign(window, { stopTyping: () => end(false) });
      });
    case "screen_type_stop":
      (window as unknown as { stopTyping: () => void }).stopTyping();
      return;
    case "prefs":
      return { ...prefs };
    case "prefs_set":
      if ((args.prefs as typeof prefs).shortcut === 3) throw "another program uses these keys already. Choose others";
      prefs = args.prefs as typeof prefs;
      return;
    case "talk_send":
      if (String(args.text).includes("fail")) throw "that computer has an older version of NEXUS";
      say(args.fingerprint, true, String(args.text).trim());
      setTimeout(() => say(args.fingerprint, false, "Thanks, got it"), 1500);
      return;
    case "talk_news":
      return messages.findLast((message) => !message.mine) ?? null;
    case "talk_all":
      return messages.filter((message) => message.peer === args.fingerprint);
    case "talk_open":
      ((window as unknown as { links?: unknown[] }).links ??= []).push(args.link);
      return;
    case "same_status":
      return [...same];
    case "same_choose": {
      const one = { peer: args.fingerprint, folder: "/Users/sam/Documents/A folder with a rather long name for work", count: 12, state: "alone", name: null as string | null, left: 0, held: 0, skipped: 0, problem: null };
      const next = (more: object) => (same = same.length ? [{ ...one, ...more }] : []);
      same = [one];
      setTimeout(() => next({ state: "working", name: "Plans/Kitchen.pdf", left: 3 }), 2500);
      setTimeout(() => next({ state: "same", count: 16, skipped: 2 }), 5000);
      return true;
    }
    case "same_stop":
      same = [];
      return;
    case "same_answer":
      same = same.map((one) => ({ ...one, held: 0, count: args.delete ? 18 : 60 }));
      return;
    case "same_show":
      if (args.kept) throw "Nothing was replaced or deleted yet.";
      return;
    case "files_get":
      return moveFiles("incoming", args.fingerprint);
    case "files_answer":
      if (args.accept) return moveFiles("incoming", hex(11));
      files = { ...files, asked: null };
      return;
    case "files_stop": {
      const way = args.incoming ? "incoming" : "outgoing";
      files = { ...files, [way]: null, ended: { peer: hex(11), incoming: args.incoming, count: 2, error: "stopped" } };
      return;
    }
    case "files_show":
      return;
    case "opens_itself":
      return itself;
    case "set_opens_itself":
      itself = Boolean(args.on);
      return;
    case "display_driver":
      return driver;
    case "open_display_driver":
      setTimeout(() => (driver = true), 2000);
      return;
    case "clip_status":
      return { ...clip, keeping: prefs.copies, blocked: clip.on || prefs.copies ? clip.blocked : null };
    case "clip_set":
      clip = { ...clip, on: Boolean(args.on), partners: [] };
      if (args.on) setTimeout(() => (clip = { ...clip, partners: Object.keys(links) }), 4000);
      return;
    case "open_paste_settings":
      clip = { ...clip, blocked: null };
      return;
    case "phone_start":
      // Permission arrives a few seconds after opening settings, then a sample phone joins.
      if (!allowed || Date.now() < allowed) return { kind: "needsPermission", limited: true, split: true };
      phone = { kind: "on", link: "nexus://phone?v=1&a=192.0.2.10:49050&k=sample", phone: null, watching: false, received: null, sending: null, sent: null };
      setTimeout(() => (phone = { ...phone, phone: "Sample phone", watching: true, received: "Holiday photo.jpg" }), 2500);
      return phone;
    case "open_control_settings":
      allowed = Date.now() + 3000;
      return;
    case "show_received":
      return;
    case "send_to_phone":
      phone = { ...phone, sent: null, sending: { name: "Report.pdf", percent: 40, waiting: 2 } };
      setTimeout(() => {
        if (phone.sending) phone = { ...phone, sending: null, sent: { name: "Report.pdf", error: null } };
      }, 4000);
      return;
    case "stop_sending":
      phone = { ...phone, sending: null, sent: { name: "Report.pdf", error: "stopped" } };
      return;
    case "reopen":
      location.reload();
      return;
    case "phone_stop":
      phone = { kind: "off" };
      return;
    case "phone_status":
      return phone;
    case "ping":
      await wait(500);
      if (String(args.address).endsWith(".99")) throw "deadline has elapsed";
      return { samples: 100, p50: 1.234, p95: 2.345 };
    case "loopback":
      await wait(400);
      return { samples: 100, p50: 0.123, p95: 0.234 };
    case "pair": {
      const cancelled = new Promise<never>((_, reject) => {
        cancel = () => reject("Pairing cancelled.");
      });
      const run = (async () => {
        // Nobody comes to a computer that waits. Sample address .99 does not answer.
        if (!args.address) await new Promise(() => {});
        await wait(1200);
        if (String(args.address).endsWith(".99")) throw "the other device did not answer";
        const reply = new Promise<boolean>((done) => (answer = done));
        window.dispatchEvent(new CustomEvent("pair-approval", { detail: { code: "482913", name: "Sample Laptop" } }));
        if (!(await reply)) throw "pairing was not approved on this device";
        await wait(600);
        const peer = "7E57".repeat(16);
        if (!peers.includes(peer)) peers.push(peer);
        return { fingerprint: peer, name: "Sample Laptop", address: "192.0.2.24" };
      })();
      return Promise.race([run, cancelled]);
    }
    case "answer_pair":
      return answer?.(Boolean(args.approve));
    case "cancel_pair":
      return cancel?.();
  }
  throw `unknown command ${command}`;
}
