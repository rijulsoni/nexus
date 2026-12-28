import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Status = {
  name: string;
  platform: string;
  ip: string | null;
  visible: boolean;
  sessionPort: number | null;
  version: string;
  permissions: [string, string][];
};
export type Nearby = { name: string; address: string };
/** The number to compare, and what the other computer calls itself. */
export type Question = { code: string; name: string };
export type Paired = { fingerprint: string; name: string; address: string };
export type Link =
  | { kind: "connecting" }
  | {
      kind: "connected";
      rtt: number | null;
      /** Of NEXUS there. Control and the screen do not work if it is older or newer. If it is silent, it is older but they may. */
      version?: "older" | "newer" | "silent" | null;
      system?: System | null;
      /** The router gave it a new address, and it was found there. */
      moved?: { from: string; to: string } | null;
      /** Its network cards, with which it can be woken later. */
      cards?: string[];
      /** Null if it has none, or has not said. */
      battery?: Battery | null;
    }
  | { kind: "waiting"; reason: string; retry: number }
  | { kind: "ended"; reason: string };
export type Battery = { percent: number; plugged: boolean };
/** Something another computer did with this one. `at` is in seconds since 1970. */
export type Past = {
  at: number;
  /** A fingerprint, or `phone:` and a name. */
  peer: string;
  /** What it was called then. */
  name: string;
  kind: "connected" | "disconnected" | "watching" | "seeing" | "controlling" | "ended" | "unwatched" | "looked" | "took" | "sent" | "got" | "locked" | "slept" | "restarted" | "hid" | "made" | "renamed" | "trashed" | "closed";
  /** Of files, and there may be more than are named. */
  names?: string[];
  count?: number;
};
export type System = "mac" | "windows";
export type Power = "lock" | "sleep" | "restart";
export type Phone =
  | { kind: "off" }
  | { kind: "needsPermission"; limited: boolean; split: boolean }
  | { kind: "on"; link: string; phone: string | null; watching: boolean; received: string | null; sending: Sending | null; sent: Sent | null };
export type Sending = { name: string; percent: number; waiting: number };
export type Sent = { name: string; error: string | null };
/** `screen` when only seeing the screen is missing. */
export type Permission = { limited: boolean; split: boolean; screen: boolean };
/** What is done in the picture of another screen. Places go from 0 to 1. */
export type Input =
  | { kind: "point"; display: number; x: number; y: number }
  | { kind: "key"; usage: number; down: boolean }
  | { kind: "button"; button: "left" | "right" | "middle"; down: boolean }
  | { kind: "wheel"; x: number; y: number };
export type Control = {
  supported: boolean;
  /** A computer waiting for an answer here. */
  asked: { id: number; peer: string; screen: boolean } | null;
  /** The computer that controls this one. */
  hosted: string | null;
  /** That computer sees the screen too. */
  watched: boolean;
  /** And that is all it does. */
  only?: boolean;
  /** It would like to use this computer too. */
  wants?: boolean;
  /** `watching` if the other computer lets this one see it but not use it. `driving` while the pointer is there. Otherwise it waits here for the edge. */
  outgoing: { peer: string; granted: boolean; driving: boolean; screen: boolean; displays?: number; extra?: boolean; second?: boolean; /** Text can be typed there, and is being typed. */ letters?: boolean; typing?: boolean; watching?: boolean; /** Someone here asked it for more. */ wishing?: boolean } | null;
  /** `passing` is set if nobody wanted the end, so that asking again may help. */
  note: { peer: string; text: string; passing?: Passing | null } | null;
};
export type Passing = "lost" | "busy";
export type Clip = {
  supported: boolean;
  on: boolean;
  /** The last copies are kept here. */
  keeping?: boolean;
  /** Why macOS keeps NEXUS from reading what is copied here. Text still arrives. */
  blocked: "asks" | "denied" | null;
  /** Connected computers that share too. */
  partners: string[];
};
/** `paused` until the computers are connected again. */
export type Moving = { peer: string; name: string | null; percent: number; waiting: number; paused?: boolean };
/** Files between this computer and another one. `name` is absent until the other side agreed. */
export type Files = {
  asked: { id: number; peer: string; names: string[]; more: number; count: number; size: number } | null;
  incoming: Moving | null;
  outgoing: Moving | null;
  ended: { peer: string; incoming: boolean; copied: boolean; count: number; /** Where they arrived, if not in Downloads. */ folder?: string | null; error: string | null } | null;
};
export type Dragged = { over: boolean; sent: boolean; error: string | null };
/** A camera or microphone of this computer. */
export type Named = { id: string; name: string };
/** Whose microphone is on, by fingerprint, and what happens here with the one that arrives. */
export type Mic = {
  supported: boolean;
  outgoing: string | null;
  incoming: string | null;
  way: "off" | "speakers" | "cable";
  note: { peer: string; text: string } | null;
};
/** Whose camera is on, by fingerprint: this one for another computer, or the other way round. */
export type Camera = {
  supported: boolean;
  outgoing: string | null;
  incoming: string | null;
  /** Whether programs on this computer can use the incoming one, and whether they can now. */
  webcam_supported: boolean;
  webcam: boolean;
  /** What it is called there. */
  webcam_name: string;
  note: { peer: string; text: string } | null;
};
/** A folder of another computer. `folder` is empty where one begins. */
export type Folder = {
  folder: string;
  parent: string;
  /** `changed` is in seconds since 1970, or 0. */
  entries: { name: string; path: string; folder: boolean; size: number; changed: number }[];
  /** It has more than are listed. */
  more: boolean;
};
/** How a text begins, or a small picture with four bytes a pixel. Both may be missing. */
export type Peek = { text: string; width: number; height: number; pixels: Uint8ClampedArray<ArrayBuffer> };
/** In megabits a second there and back, milliseconds before and while the line is full, and a share from 0 to 1. */
export type Speed = { up: number; down: number; quiet: number; busy: number; lost: number };
/** Between the people at two computers. `at` is in seconds since 1970. */
export type Message = { id: number; peer: string; mine: boolean; text: string; at: number };
/** A folder that is kept the same as one on another computer. */
export type Same = {
  peer: string;
  folder: string;
  count: number;
  state: "reading" | "away" | "alone" | "working" | "same";
  /** The file that is on its way, and how many follow. */
  name: string | null;
  left: number;
  /** So many files were deleted over there that someone here should say so. */
  held: number;
  skipped: number;
  problem: string | null;
};
/** `idle` is in minutes, or 0 for never. `shortcut` is a place in `KEYS`. */
export type Prefs = { notify: boolean; idle: number; copies: boolean; shortcut: number };
/** What opens the screen of the other computer from anywhere, on a Mac and on a PC. */
export const KEYS = [
  ["None", "None"],
  ["Control + Option + N", "Ctrl + Alt + N"],
  ["Control + Option + Space", "Ctrl + Alt + Space"],
  ["Control + Shift + Space", "Ctrl + Shift + Space"],
] as const;
/** In bytes apart from the first, which is a percentage. What is not known is 0. */
export type Health = { processor: number; memory_used: number; memory: number; disk_free: number; disk: number };
/** Open on another computer. `processor` is in percent of all there, and `stuck` is only known of a PC. */
export type Program = { id: number; name: string; processor: number; memory: number; stuck: boolean };
/** `text` is how it begins, and there may be more of it. */
export type Copy = { id: number; text: string; more: boolean };
/** Something that a computer does later. `peer` is null for this one, and `left`, in seconds, when it waits for files. */
export type Later = { id: number; peer: string | null; what: Power; left: number | null; failed: string | null };
export const IDLE = [0, 5, 15, 30, 60, 120];
export type Timing = { samples: number; p50: number; p95: number };

/** It may soon switch itself off. */
export const isLow = (battery: Battery) => battery.percent <= 20 && !battery.plugged;

/** True in a plain browser during development, where sample data stands in for Rust. */
export const isPreview = import.meta.env.DEV && !isTauri();

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (isPreview) return (await import("./preview")).call(command, args) as Promise<T>;
  return invoke<T>(command, args);
}

/** Sends bytes as they are, because as numbers in a list they would be slow. */
async function give(command: string, bytes: Uint8Array, headers: Record<string, string> = {}): Promise<void> {
  if (isPreview) return void (await (await import("./preview")).call(command, { bytes }));
  await invoke(command, bytes, { headers });
}

/** The name of the latest release, or null if there is none yet. The only thing here that asks the internet. */
export async function latestRelease(): Promise<string | null> {
  if (isPreview) return call<string | null>("latest");
  const answer = await fetch("https://api.github.com/repos/rijulsoni/nexus/releases/latest", {
    cache: "no-store",
    credentials: "omit",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(15_000),
  });
  if (answer.status === 404) return null;
  if (!answer.ok) throw `GitHub answered ${answer.status}`;
  const { tag_name } = await answer.json();
  return typeof tag_name === "string" && /^v?\d+\.\d+/.test(tag_name) ? tag_name.slice(0, 20) : null;
}

export const api = {
  /** Of the window's own frame. Null for that of the system. */
  setTheme: (theme: "light" | "dark" | null) => call<void>("theme_set", { theme }),
  status: () => call<Status>("status"),
  identity: (create: boolean) => call<string | null>("identity", { create }),
  setName: (name: string) => call<void>("set_name", { name }),
  peers: () => call<string[]>("peers"),
  revoke: (fingerprint: string) => call<void>("revoke", { fingerprint }),
  setVisible: (on: boolean) => call<void>("set_visible", { on }),
  setListening: (on: boolean) => call<void>("set_listening", { on }),
  discover: () => call<Nearby[]>("discover"),
  ping: (address: string, fingerprint: string) => call<Timing>("ping", { address, fingerprint }),
  loopback: () => call<Timing>("loopback"),
  /** Asks a sleeping computer in this network to wake up. Nothing says whether it did. */
  wake: (cards: string[]) => call<void>("wake", { cards }),
  connect: (address: string, fingerprint: string) =>
    call<void>("connect", { address, fingerprint }),
  disconnect: (fingerprint: string) => call<void>("disconnect", { fingerprint }),
  links: () => call<Record<string, Link>>("links"),
  /** Newest first. */
  history: () => call<Past[]>("history"),
  historyClear: () => call<void>("history_clear"),
  /** For the menu bar, which cannot read the labels kept here. */
  setNames: (names: Record<string, string>) => call<void>("set_names", { names }),
  controlStatus: () => call<Control>("control_status"),
  /** Resolves to what macOS still has to allow, or null once the other computer is asked. */
  controlStart: (fingerprint: string, place: Place, prompt: boolean) =>
    call<Permission | null>("control_start", { fingerprint, place, prompt }),
  /**
   * `onPicture` gets one byte, 1 if the picture needs none before it, and then H.264. Or it gets
   * `SOUND`, and then what the other computer plays, or `POINTER`. More are
   * fetched only once it is done, so that they cannot pile up here. False ends it.
   */
  async screenStart(fingerprint: string, room: Room, quality: Quality, quiet: boolean, onPicture: (message: Uint8Array) => Promise<boolean>) {
    if (isPreview) return (await import("./preview")).screen(fingerprint, room, quality, quiet, onPicture);
    await call<void>("screen_start", { fingerprint, room, quality, quiet });
    await pictures(onPicture);
  },
  /** Opens a window for another display of the computer whose screen is shown. */
  screenOpen(name: string, display: number) {
    localStorage.setItem(SECOND, String(display));
    return call<void>("screen_open", { name });
  },
  /** Like `screenStart`, in that window. */
  async screenMore(room: Room, quality: Quality, onPicture: (message: Uint8Array) => Promise<boolean>) {
    if (isPreview) return (await import("./preview")).more(room, quality, onPicture);
    await call<void>("screen_more", { room, quality });
    await pictures(onPicture);
  },
  /** So the other computer sends just as many pixels as are seen here, and no sound if `quiet`. */
  screenRoom: (room: Room, quality: Quality, quiet: boolean) => call<void>("screen_room", { room, quality, quiet }),
  fullScreen: (on: boolean) => call<void>("full_screen", { on }),
  screenInput: (inputs: Input[]) => call<void>("screen_input", { inputs }),
  openScreenSettings: () => call<void>("open_screen_settings"),
  controlLeave: () => call<void>("control_leave"),
  /** With `watch` the other computer sees the screen and can do nothing here. */
  controlAnswer: (id: number, allow: boolean, prompt: boolean, watch = false) =>
    call<Permission | null>("control_answer", { id, allow, watch, prompt }),
  /** Lets the computer that sees this one use it too, or only watch. No answers one that asks. */
  controlChange: (peer: string, control: boolean, prompt: boolean) =>
    call<Permission | null>("control_change", { peer, control, prompt }),
  /** Asks the computer that lets this one only watch for more. */
  controlWish: () => call<void>("control_wish"),
  controlStop: () => call<void>("control_stop"),
  /** The computers that may use this one without being asked about. */
  unattended: () => call<string[]>("unattended"),
  /** Resolves to what macOS still has to allow, or null once it is done. */
  unattendedSet: (fingerprint: string, on: boolean, prompt: boolean) =>
    call<Permission | null>("unattended_set", { fingerprint, on, prompt }),
  filesStatus: () => call<Files>("files_status"),
  /** Files dropped on the window are for that computer, until it is null. */
  filesAim: (fingerprint: string | null) => call<void>("files_aim", { fingerprint }),
  /** Files are dragged over the window or were dropped on it, while `filesAim` has a computer. */
  onDragged(tell: (dragged: Dragged) => void): () => void {
    if (isPreview) {
      const heard = (event: Event) => tell((event as CustomEvent<Dragged>).detail);
      window.addEventListener("dragged", heard);
      return () => window.removeEventListener("dragged", heard);
    }
    const stop = listen<Dragged>("dragged", (event) => tell(event.payload));
    return () => void stop.then((unlisten) => unlisten());
  },
  filesSend: (fingerprint: string) => call<void>("files_send", { fingerprint }),
  /** Into that folder over there. False if nothing was chosen. */
  filesPut: (fingerprint: string, folder: string) => call<boolean>("files_put", { fingerprint, folder }),
  /** Turn the screen that is looked at black for whoever is there, or no more. */
  screenHide: (fingerprint: string, on: boolean) => call<void>("screen_hide", { fingerprint, on }),
  /** Lock a connected computer, put it to sleep or restart it. */
  powerAsk: (fingerprint: string, what: Power) => call<void>("power_ask", { fingerprint, what }),
  /** How busy a connected computer is. Takes about a second. */
  programs: (fingerprint: string) => call<Program[]>("programs", { fingerprint }),
  programClose: (fingerprint: string, id: number, name: string, force: boolean) => call<void>("program_close", { fingerprint, id, name, force }),
  health: (fingerprint: string) => call<Health>("health", { fingerprint }),
  laterStatus: () => call<Later[]>("later_status"),
  /** In so many seconds, or null for when the files that are on their way have arrived. */
  laterSet: (fingerprint: string | null, what: Power, seconds: number | null) => call<void>("later_set", { fingerprint, what, seconds }),
  laterCancel: (id: number) => call<void>("later_cancel", { id }),
  /** Newest first. */
  copies: () => call<Copy[]>("copies"),
  copiesUse: (id: number) => call<void>("copies_use", { id }),
  copiesClear: () => call<void>("copies_clear"),
  /** Types what is copied here on the computer whose screen is shown. False if it was stopped. */
  screenType: () => call<boolean>("screen_type"),
  screenTypeStop: () => call<void>("screen_type_stop"),
  /** Someone pressed the keys from the settings, and the window is in front now. */
  onShortcut(act: () => void): () => void {
    if (isPreview) {
      window.addEventListener("shortcut", act);
      return () => window.removeEventListener("shortcut", act);
    }
    const stop = listen("shortcut", act);
    return () => void stop.then((unlisten) => unlisten());
  },
  /** What is in a folder there, or where to begin if it is empty. */
  filesLook: (fingerprint: string, folder: string) => call<Folder>("files_look", { fingerprint, folder }),
  /** Files with these words in their names, in that folder or everywhere. */
  filesSearch: (fingerprint: string, folder: string, words: string) => call<Folder>("files_search", { fingerprint, folder, words }),
  /** What a file there looks like, without getting it. */
  async filesPeek(fingerprint: string, path: string): Promise<Peek> {
    const all = await call<ArrayBuffer>("files_peek", { fingerprint, path });
    const sizes = new DataView(all);
    const [width, height] = [sizes.getUint32(0), sizes.getUint32(4)];
    const end = 8 + width * height * 4;
    return { width, height, pixels: new Uint8ClampedArray(all.slice(8, end)), text: new TextDecoder().decode(all.slice(end)) };
  },
  filesFolder: (fingerprint: string, within: string, name: string) => call<void>("files_folder", { fingerprint, within, name }),
  filesRename: (fingerprint: string, path: string, name: string) => call<void>("files_rename", { fingerprint, path, name }),
  filesTrash: (fingerprint: string, paths: string[]) => call<void>("files_trash", { fingerprint, paths }),
  speedTest: (fingerprint: string) => call<Speed>("speed_test", { fingerprint }),
  prefs: () => call<Prefs>("prefs"),
  setPrefs: (prefs: Prefs) => call<void>("prefs_set", { prefs }),
  talkSend: (fingerprint: string, text: string) => call<void>("talk_send", { fingerprint, text }),
  /** The latest message from elsewhere. */
  talkNews: () => call<Message | null>("talk_news"),
  talkAll: (fingerprint: string) => call<Message[]>("talk_all", { fingerprint }),
  talkOpen: (link: string) => call<void>("talk_open", { link }),
  sameStatus: () => call<Same[]>("same_status"),
  /** False if no folder was chosen. */
  sameChoose: (fingerprint: string) => call<boolean>("same_choose", { fingerprint }),
  sameStop: (fingerprint: string) => call<void>("same_stop", { fingerprint }),
  sameAnswer: (fingerprint: string, remove: boolean) => call<void>("same_answer", { fingerprint, delete: remove }),
  sameShow: (fingerprint: string, kept: boolean) => call<void>("same_show", { fingerprint, kept }),
  /** They arrive like files that were sent, without a question. */
  filesGet: (fingerprint: string, paths: string[]) => call<void>("files_get", { fingerprint, paths }),
  filesAnswer: (id: number, accept: boolean) => call<void>("files_answer", { id, accept }),
  filesStop: (incoming: boolean) => call<void>("files_stop", { incoming }),
  filesShow: () => call<void>("files_show"),
  /** All of these are about new files in Downloads. */
  screenshotSave: (name: string, picture: Uint8Array) => give("screenshot_save", picture, { name }),
  recordingStart: (name: string) => call<void>("recording_start", { name }),
  recordingAdd: (part: Uint8Array) => give("recording_add", part),
  recordingEnd: () => call<void>("recording_end"),
  recordShow: () => call<void>("record_show"),
  /** Whether the system opens NEXUS when the user logs in. */
  opensItself: () => call<boolean>("opens_itself"),
  setOpensItself: (on: boolean) => call<void>("set_opens_itself", { on }),
  /** Whether this PC has the driver for an extra display, or null where none is needed. */
  displayDriver: () => call<boolean | null>("display_driver"),
  openDisplayDriver: () => call<void>("open_display_driver"),
  cameraStatus: () => call<Camera>("camera_status"),
  /** The cameras of this computer, the usual one first. */
  cameraList: () => call<Named[]>("camera_list"),
  cameraStart: (fingerprint: string, camera?: string) => call<void>("camera_start", { fingerprint, camera }),
  cameraStop: () => call<void>("camera_stop"),
  cameraDecline: () => call<void>("camera_decline"),
  /** False when this Mac has no OBS, which it takes. */
  cameraWebcam: (on: boolean) => call<boolean>("camera_webcam", { on }),
  cameraObsPage: () => call<void>("camera_obs_page"),
  /** Like `screenStart`, for the camera of the other computer. Resolves once it is off. */
  async cameraWatch(onPicture: (message: Uint8Array) => Promise<boolean>) {
    if (isPreview) return (await import("./preview")).camera(onPicture);
    for (let next = 0; ; ) {
      const all = new Uint8Array(await call<ArrayBuffer>("camera_next", { next }));
      if (!all.length) return;
      next = Number(new DataView(all.buffer).getBigUint64(0));
      for (const picture of split(all.subarray(8))) if (!(await onPicture(picture))) return;
    }
  },
  micStatus: () => call<Mic>("mic_status"),
  /** The microphones of this computer, the usual one first. */
  micList: () => call<Named[]>("mic_list"),
  micStart: (fingerprint: string, mic: string | undefined, clean: boolean) => call<void>("mic_start", { fingerprint, mic, clean }),
  micStop: () => call<void>("mic_stop"),
  /** For the cable, resolves to the microphone to choose in other programs, or null without one. */
  micUse: (way: Mic["way"]) => call<string | null>("mic_use", { way }),
  micDecline: () => call<void>("mic_decline"),
  micCablePage: () => call<void>("mic_cable_page"),
  clipStatus: () => call<Clip>("clip_status"),
  clipSet: (on: boolean) => call<void>("clip_set", { on }),
  openPasteSettings: () => call<void>("open_paste_settings"),
  phoneStart: (prompt: boolean) => call<Phone>("phone_start", { prompt }),
  openControlSettings: () => call<void>("open_control_settings"),
  reopen: () => call<void>("reopen"),
  showReceived: () => call<void>("show_received"),
  sendToPhone: () => call<void>("send_to_phone"),
  stopSending: () => call<void>("stop_sending"),
  phoneStop: () => call<void>("phone_stop"),
  phoneStatus: () => call<Phone>("phone_status"),
  /** Without an address it waits for the other computer. */
  pair: (address: string | null) => call<Paired>("pair", { address }),
  answerPair: (approve: boolean) => call<void>("answer_pair", { approve }),
  cancelPair: () => call<void>("cancel_pair"),
};

/** Width and height in pixels here, and the number of the display there, from 0. */
export type Room = [number, number, number];
/** Places in `QUALITIES`. The other computer knows them by these numbers. */
export type Quality = 0 | 1 | 2;
export const QUALITIES = [
  ["Auto", "Clear on a good connection. On a slow one it blurs a little to stay quick"],
  ["Sharp", "Stays clear on a slow connection too, but moves less smoothly there"],
  ["Data saver", "For a hotspot. A smaller picture with about a fifth of the data"],
] as const;
const QUALITY = "nexus.quality";
function qualities(): Record<string, Quality> {
  try {
    return JSON.parse(localStorage.getItem(QUALITY) ?? "{}");
  } catch {
    return {};
  }
}
async function pictures(onPicture: (message: Uint8Array) => Promise<boolean>) {
  for (;;) {
    const all = new Uint8Array(await call<ArrayBuffer>("screen_next"));
    if (!all.length) return;
    for (const picture of split(all)) if (!(await onPicture(picture))) return;
  }
}

/** The computer whose screen was opened last. */
const VIEWED = "nexus.viewed";
export const readViewed = () => localStorage.getItem(VIEWED);
export const writeViewed = (peer: string) => localStorage.setItem(VIEWED, peer);

/** The display that the second window begins with. */
const SECOND = "nexus.second";
export const readSecond = () => Number(localStorage.getItem(SECOND)) || 0;

/** What was last chosen for the screen of that computer. */
export const readQuality = (peer: string): Quality => qualities()[peer] ?? 0;
export const writeQuality = (peer: string, quality: Quality) =>
  localStorage.setItem(QUALITY, JSON.stringify({ ...qualities(), [peer]: quality }));
/** The number of a display that the other computer adds, only to be shown here. */
export const EXTRA = 255;
export const SOUND = 2;
/** Where the pointer is over there: how far to the right and down, two bytes each, or nothing. */
export const POINTER = 3;

/** Takes apart what `screen_next` returns: a byte, four for the length, and the picture. */
export function* split(all: Uint8Array) {
  const sizes = new DataView(all.buffer, all.byteOffset, all.byteLength);
  for (let at = 0; at < all.length; ) {
    const end = at + 5 + sizes.getUint32(at + 1);
    // The byte moves next to its picture, over the end of the length.
    all[at + 4] = all[at];
    yield all.subarray(at + 4, end);
    at = end;
  }
}

/** Runs `handler` when both devices are connected and this one must approve. */
export function onApproval(handler: (question: Question) => void): () => void {
  if (isPreview) {
    const on = (event: Event) => handler((event as CustomEvent<Question>).detail);
    window.addEventListener("pair-approval", on);
    return () => window.removeEventListener("pair-approval", on);
  }
  const stop = listen<Question>("pair-approval", (event) => handler(event.payload));
  return () => void stop.then((off) => off());
}

/** Fingerprints are compared without separators or case. */
export const compact = (value: string) => value.replace(/[\s:]/g, "").toUpperCase();

/** Where the other computer stands, seen from this one. */
export type Place = "left" | "right" | "above" | "below";

/** Labels are local conveniences. Trust itself is keyed only by fingerprint, in Rust. */
export type Label = {
  name: string;
  address: string;
  /** Its network cards, with which it can be woken. */
  cards?: string[];
  /** Without it, on the right. */
  place?: Place;
  /** From versions that knew only left and right. */
  onLeft?: boolean;
};
export const placeOf = (label?: Label): Place => label?.place ?? (label?.onLeft ? "left" : "right");
/** What was on when NEXUS was last used, and is turned on again when it starts. */
type Start = { listening: boolean; connect: string[] };
const START = "nexus.start";
export function readStart(): Start {
  const nothing = { listening: false, connect: [] };
  try {
    return { ...nothing, ...JSON.parse(localStorage.getItem(START) ?? "{}") };
  } catch {
    return nothing;
  }
}
const writeStart = (start: Partial<Start>) =>
  localStorage.setItem(START, JSON.stringify({ ...readStart(), ...start }));
export const keepListening = (listening: boolean) => writeStart({ listening });
export const keepConnected = (peer: string, on: boolean) =>
  writeStart({ connect: [...readStart().connect.filter((other) => other !== peer), ...(on ? [peer] : [])] });

/** Whether steady noise is taken out of the microphone. */
const CLEAN = "nexus.clean";
export const readClean = () => localStorage.getItem(CLEAN) === "on";
export const writeClean = (on: boolean) => localStorage.setItem(CLEAN, on ? "on" : "off");

/** Folders of other computers that are often opened, by fingerprint. */
const PINS = "nexus.pins";
function pins(): Record<string, string[]> {
  try {
    return JSON.parse(localStorage.getItem(PINS) ?? "{}");
  } catch {
    return {};
  }
}
export const readPins = (peer: string): string[] => pins()[peer] ?? [];
export const writePins = (peer: string, folders: string[]) =>
  localStorage.setItem(PINS, JSON.stringify({ ...pins(), [peer]: folders }));

const LABELS = "nexus.labels";
export function readLabels(): Record<string, Label> {
  try {
    return JSON.parse(localStorage.getItem(LABELS) ?? "{}");
  } catch {
    return {};
  }
}
export const writeLabels = (labels: Record<string, Label>) =>
  localStorage.setItem(LABELS, JSON.stringify(labels));
