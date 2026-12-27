import { Handshake, type Session } from "./noise.ts";

type Bytes = Uint8Array<ArrayBuffer>;
export type Target = { address: string; secret: Bytes };
export type Key = "enter" | "backspace" | "tab" | "escape" | "up" | "down" | "left" | "right";
export type MediaKey = "play" | "next" | "previous" | "louder" | "quieter" | "mute";
export type Message =
  | { t: "move" | "scroll"; x: number; y: number }
  /** A place on the computer's display `d`, from 0 to 1. The main one is 0, also without it. */
  | { t: "point"; x: number; y: number; d?: number }
  /** The room for its pictures, in pixels, and which display they show. */
  | { t: "screen" | "room"; w: number; h: number; d?: number }
  /** Whether its sound comes with the pictures. */
  | { t: "hear"; on: boolean }
  | { t: "seen" | "screenoff" }
  | { t: "click"; b: "left" | "right" }
  | { t: "hold"; on: boolean }
  | { t: "text" | "setclip"; s: string }
  | { t: "key"; k: Key }
  | { t: "swipe"; d: "left" | "right" | "up" | "down" }
  | { t: "zoom"; in: boolean }
  | { t: "power"; w: "sleep" | "restart" }
  | { t: "media"; k: MediaKey }
  | { t: "getclip" | "apps" | "lock" }
  | { t: "launch"; name: string }
  /** What is in the folder `n` of `p`, without the first `from`. Where one begins if both are empty. */
  | { t: "look"; p: string; n: string; from: number }
  /** Brings the file `n` of the folder `p` here, like one that was sent. */
  | { t: "take"; p: string; n: string }
  /** Nothing more of what was asked for, after the file that is on its way. */
  | { t: "untake" }
  /** What has these words in its name, in the folder `p` and all inside. Everywhere if it is empty. */
  | { t: "find"; p: string; s: string };
/** In a folder of the computer. `s` is its size, which folders lack, and `p` where it is if not simply in there. */
export type Item = { n: string; p?: string; s?: number };
/** `folder` is empty where one begins. */
export type Listing = { folder: string; parent: string; from: number; entries: Item[]; more: boolean };
/** Each entry says where it is. */
export type Found = { folder: string; words: string; entries: Item[]; more: boolean };
/** Answers meant for the screen. */
export type Answer =
  | { t: "clip" | "error"; s: string }
  /** Pictures follow, sealed with this key. There are `n` displays. */
  | { t: "screen"; k: string; n?: number }
  | { t: "screenoff"; s: string }
  | ({ t: "folder" } & Listing)
  | ({ t: "found" } & Found)
  | { t: "nofolder"; s: string }
  | { t: "apps"; names: string[] };
/** Something to send, read piece by piece. */
export type Source = {
  name: string;
  size: number;
  read: (from: number, length: number) => Promise<Bytes>;
};
/** Where a file from the computer goes. `cancel` may follow any of the others. */
export type Sink = {
  write: (piece: Bytes) => Promise<void>;
  finish: () => Promise<void>;
  cancel: () => void;
};
/** `within` names the folders that the file belongs into, with `/` between them, and `left` files follow. */
export type Save = (name: string, size: number, more: { within: string; left: number }) => Promise<Sink>;
type Inbound = {
  id: number;
  size: number;
  received: number;
  over: boolean;
  session: Session;
  sink?: Sink;
  /** Pieces are written one after another. */
  work: Promise<void>;
};
type Reply =
  | { t: "file"; id: number; name: string; size: number; within?: string; left?: number }
  | { t: "filestop"; id: number }
  | { t: "got"; n: number }
  | { t: "saved"; name: string }
  | { t: "fileerror"; s: string }
  | { t: "hello"; name: string; screen?: boolean; power?: boolean; files?: boolean; find?: boolean; hear?: boolean }
  | { t: "pong" }
  | Answer;

export type State =
  | { kind: "connecting" }
  /** What older ones cannot do: show the screen, sleep or restart, show their files, search them or send whole folders, and send sound or another display. */
  | { kind: "ready"; computer: string; screen: boolean; power: boolean; files: boolean; find: boolean; hear: boolean }
  | { kind: "retrying"; reason: string }
  /** The code no longer works, so retrying is pointless. */
  | { kind: "refused" };

const PING = 2000;
const SILENCE = 6000;
const LONGEST_RETRY = 8000;
/** Small enough that pointer movement slips in between, and a few on the way at once. */
const PIECE = 32 * 1024;
const AHEAD = 4 * PIECE;
/** In UTF-16 units, each at most three bytes. */
const LONGEST_TEXT = 8000;
/** Opening a picker can pause the app long enough to lose the connection. */
const RETURN = 12_000;

function fromBase64Url(text: string): Bytes {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  const out: number[] = [];
  let bits = 0;
  let value = 0;
  for (const char of text) {
    const digit = alphabet.indexOf(char);
    if (digit < 0) throw new Error("bad code");
    value = ((value << 6) | digit) & 0xffff;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((value >> bits) & 0xff);
    }
  }
  return new Uint8Array(out);
}

/** Reads the text of a NEXUS QR code, or returns undefined for anything else. */
export function parseCode(text: string): Target | undefined {
  const match = /^nexus:\/\/phone\?v=1&a=([0-9a-fA-F.:[\]]+:\d{1,5})&k=([\w-]{43})$/.exec(
    text.trim(),
  );
  return match ? { address: match[1], secret: fromBase64Url(match[2]) } : undefined;
}

/** One encrypted connection to a computer, reopened when it drops. */
export class Link {
  private socket?: WebSocket;
  private session?: Session;
  private failures = 0;
  /** Times in a row that the computer hung up during the greeting. */
  private refusals = 0;
  private closed = false;
  private ready = false;
  private transfer?: { got: (n: number) => void; end: (error?: Error, name?: string) => void };
  private inbound?: Inbound;
  private retry?: ReturnType<typeof setTimeout>;
  private beat?: ReturnType<typeof setInterval>;
  private target: Target;
  private name: string;
  private random: () => Bytes;
  private onState: (state: State) => void;
  private onReply: (reply: Answer) => void;
  private save?: Save;
  private onPicture?: (sealed: string) => void;

  constructor(
    target: Target,
    name: string,
    random: () => Bytes,
    onState: (state: State) => void,
    onReply: (reply: Answer) => void,
    save?: Save,
    onPicture?: (sealed: string) => void,
  ) {
    this.target = target;
    this.name = name;
    this.random = random;
    this.onState = onState;
    this.onReply = onReply;
    this.save = save;
    this.onPicture = onPicture;
    this.open();
  }

  /** Returns false when there is no connection. Input is never queued for later. */
  send(message: Message): boolean {
    if (message.t !== "text") return this.write(message);
    // The computer hangs up on text over 32 KB, such as a long one pasted while typing live.
    const { s } = message;
    for (let from = 0; from < s.length; ) {
      let to = Math.min(s.length, from + LONGEST_TEXT);
      // Never between the two halves of an emoji.
      if (to < s.length && /[\ud800-\udbff]/.test(s[to - 1])) to--;
      if (!this.write({ t: "text", s: s.slice(from, to) })) return false;
      from = to;
    }
    return true;
  }

  /** Sends one file and returns the name it was saved under. One at a time. */
  async sendFile(
    source: Source,
    onProgress: (part: number) => void,
    stopped: () => boolean,
  ): Promise<string> {
    if (this.transfer) throw new Error("Another file is being sent.");
    const until = Date.now() + RETURN;
    while (!this.ready) {
      if (this.closed || Date.now() > until) throw new Error("Not connected.");
      await new Promise((done) => setTimeout(done, 100));
    }
    let received = 0;
    let wake = () => {};
    let ended = false;
    const finished = new Promise<string>((done, failed) => {
      this.transfer = {
        got: (n) => {
          received = n;
          onProgress(source.size ? n / source.size : 1);
          wake();
        },
        end: (error, name = source.name) => {
          ended = true;
          this.transfer = undefined;
          wake();
          if (error) failed(error);
          else done(name);
        },
      };
    });
    // Reported by the return below. This only keeps it from counting as unhandled.
    finished.catch(() => {});
    const quit = (reason: string) => this.transfer?.end(new Error(reason));
    this.write({ t: "file", name: source.name, size: source.size });
    for (let sent = 0; sent < source.size && !ended; ) {
      if (stopped()) {
        this.write({ t: "filestop" });
        quit("Stopped.");
        break;
      }
      if (sent - received >= AHEAD) {
        await new Promise<void>((done) => (wake = done));
        continue;
      }
      let piece: Bytes;
      try {
        piece = await source.read(sent, Math.min(PIECE, source.size - sent));
        if (!piece.length) throw new Error();
      } catch {
        this.write({ t: "filestop" });
        quit("Couldn’t read the file.");
        break;
      }
      if (ended) break;
      const plain = new Uint8Array(piece.length + 1);
      plain.set(piece, 1);
      this.seal(plain);
      sent += piece.length;
    }
    return finished;
  }

  /** Turn down the file that the computer is sending. */
  refuseFile() {
    const file = this.inbound;
    if (!file) return;
    this.giveUp(file);
    this.write({ t: "fileerror", id: file.id, s: "stopped on the phone" });
  }

  private accept({ id, name, size, within, left }: Reply & { t: "file" }) {
    if (this.inbound) this.giveUp(this.inbound);
    const session = this.session!;
    const file: Inbound = { id, size, received: 0, over: false, session, work: Promise.resolve() };
    this.inbound = file;
    this.queue(file, async () => {
      if (!this.save) throw new Error("this phone does not take files");
      file.sink = await this.save(name, size, { within: within ?? "", left: left ?? 0 });
    });
  }

  private queue(file: Inbound, step: () => Promise<void>) {
    const answer = (message: object) => {
      // Ids start again with each connection.
      if (this.session === file.session) this.write(message);
    };
    file.work = file.work.then(async () => {
      if (file.over) return;
      try {
        await step();
        if (file.over) return;
        if (file.received < file.size) return answer({ t: "got", id: file.id, n: file.received });
        await file.sink?.finish();
        // It is the user's now, so giving up from here on must not delete it.
        file.sink = undefined;
        if (file.over) return;
        file.over = true;
        this.inbound = undefined;
        answer({ t: "saved", id: file.id });
      } catch (reason) {
        if (file.over) return;
        this.giveUp(file);
        const s = reason instanceof Error ? reason.message.slice(0, 200) : "could not save";
        answer({ t: "fileerror", id: file.id, s });
      }
    });
  }

  private giveUp(file: Inbound) {
    file.over = true;
    if (this.inbound === file) this.inbound = undefined;
    // After the step that is still running, which may be creating the file.
    file.work = file.work.then(() => file.sink?.cancel()).catch(() => {});
  }

  /** Reconnect now instead of waiting, such as when the app returns to the front. */
  wake() {
    if (this.closed || this.socket) return;
    clearTimeout(this.retry);
    this.open();
  }

  close() {
    this.closed = true;
    clearTimeout(this.retry);
    this.drop();
  }

  private write(message: object): boolean {
    return this.seal(new Uint8Array(new TextEncoder().encode(JSON.stringify(message))));
  }

  private seal(plain: Bytes): boolean {
    if (!this.session || this.socket?.readyState !== 1) return false;
    this.socket.send(this.session.send.seal(plain));
    return true;
  }

  private drop() {
    clearInterval(this.beat);
    const socket = this.socket;
    this.socket = undefined;
    this.session = undefined;
    this.ready = false;
    this.transfer?.end(new Error("The connection dropped."));
    if (this.inbound) this.giveUp(this.inbound);
    if (socket) {
      socket.onopen = socket.onmessage = socket.onclose = socket.onerror = null;
      socket.close();
    }
  }

  private open() {
    this.onState({ kind: "connecting" });
    const handshake = new Handshake(this.target.secret, this.random);
    const socket = new WebSocket(`ws://${this.target.address}`);
    socket.binaryType = "arraybuffer";
    this.socket = socket;
    let greeted = false;
    let ready = false;
    let trouble = "";
    let heard = Date.now();

    const fail = (reason: string) => {
      if (this.socket !== socket) return;
      this.drop();
      if (this.closed) return;
      // The computer hangs up on our first message when it has a different secret. Once can
      // also be bad Wi-Fi, so give up only when it happens again.
      if (greeted && !ready && !trouble && ++this.refusals > 1)
        return this.onState({ kind: "refused" });
      const delay = Math.min(LONGEST_RETRY, 500 * 2 ** this.failures++);
      this.onState({ kind: "retrying", reason: trouble || reason });
      this.retry = setTimeout(() => this.open(), delay);
    };

    socket.onopen = () => {
      socket.send(handshake.first());
      greeted = true;
    };
    socket.onclose = () => fail("The connection dropped.");
    socket.onerror = () => fail("Can’t reach the computer.");
    socket.onmessage = (event) => {
      heard = Date.now();
      // Pieces of pictures come as text, sealed with a key of their own, and go on as they are.
      if (typeof event.data === "string") return ready ? this.onPicture?.(event.data) : undefined;
      try {
        const data = new Uint8Array(event.data as ArrayBuffer);
        if (!this.session) {
          this.session = handshake.finish(data);
          this.write({ t: "hello", name: this.name });
          return;
        }
        const plain = this.session.receive.open(data);
        if (plain[0] === 0) {
          // The rest of a file that was turned down is still on its way.
          const file = this.inbound;
          if (!file) return;
          const piece = new Uint8Array(plain.subarray(1));
          this.queue(file, async () => {
            if (file.received + piece.length > file.size) throw new Error("too much data");
            await file.sink?.write(piece);
            file.received += piece.length;
          });
          return;
        }
        const text = new TextDecoder().decode(plain);
        const reply = JSON.parse(text) as Reply;
        if (reply.t === "hello") {
          ready = this.ready = true;
          this.failures = this.refusals = 0;
          this.onState({ kind: "ready", computer: reply.name, screen: !!reply.screen, power: !!reply.power, files: !!reply.files, find: !!reply.find, hear: !!reply.hear });
        } else if (reply.t === "file") {
          this.accept(reply);
        } else if (reply.t === "filestop") {
          if (this.inbound?.id === reply.id) this.giveUp(this.inbound);
        } else if (reply.t === "got") {
          this.transfer?.got(reply.n);
        } else if (reply.t === "saved") {
          this.transfer?.end(undefined, reply.name);
        } else if (reply.t === "fileerror") {
          this.transfer?.end(new Error(`Couldn’t save on the computer: ${reply.s}`));
        } else if (reply.t !== "pong") {
          if (!ready && reply.t === "error") trouble = reply.s;
          this.onReply(reply);
        }
      } catch {
        fail("The computer sent something unexpected.");
      }
    };
    this.beat = setInterval(() => {
      if (Date.now() - heard > SILENCE) fail("The computer stopped answering.");
      else this.write({ t: "ping" });
    }, PING);
  }
}
