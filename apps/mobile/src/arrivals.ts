import { Directory, File, FileMode, Paths } from "expo-file-system";
import { Platform } from "react-native";
import type { Sink } from "./link";
import { safeFolders, safeName } from "./names";

/** A file from the computer. It stays inside the app until the user saves or opens it. */
export type Arrival = { name: string; uri: string; /** The folders that it belongs into. */ within: string[] };

/** Steps shown in the `npm start` terminal, to find where a phone fails. Never names or contents. */
const step = (what: string) => {
  if (__DEV__) console.log(`[receive] ${what}`);
};

const COPY = 256 * 1024;
let count = 0;
/** Where the user chose to save, kept while the app is open. */
let chosen: Directory | undefined;

function newFile(name: string): File {
  const all = new Directory(Paths.cache, "from-computer");
  // Files from the last time the app was open are no longer offered.
  if (!count && all.exists) all.delete();
  // A folder for each, so that two files with one name do not meet.
  const folder = new Directory(all, String(++count));
  folder.create({ intermediates: true });
  const file = new File(folder, name);
  file.create();
  return file;
}

export async function receive(
  given: string,
  size: number,
  folders: string,
  onDone: (arrival: Arrival) => void,
): Promise<Sink> {
  const name = safeName(given);
  const within = safeFolders(folders);
  if (Platform.OS === "web") {
    const pieces: Uint8Array<ArrayBuffer>[] = [];
    return {
      write: async (piece) => void pieces.push(piece),
      finish: async () => onDone({ name, within, uri: URL.createObjectURL(new Blob(pieces)) }),
      cancel: () => {},
    };
  }
  step(`start, ${size} bytes`);
  if (size > Paths.availableDiskSpace) throw new Error("not enough space on the phone");
  const file = newFile(name);
  step("created");
  const handle = file.open(FileMode.WriteOnly);
  step("opened");
  let first = true;
  return {
    write: async (piece) => {
      await handle.writeBytes(piece);
      if (first) step("first piece written");
      first = false;
    },
    finish: async () => {
      handle.close();
      step("closed");
      onDone({ name, within, uri: file.uri });
    },
    cancel: () => {
      step("cancelled");
      handle.close();
      if (file.exists) file.delete();
    },
  };
}

/** Hands the files to the phone's own viewer. On an iPhone that is also where to save them. */
export async function openArrivals(files: Arrival[]) {
  if (Platform.OS === "web") return void window.open(files[0].uri);
  step("opening in another app");
  await File.preview(files.map((file) => new File(file.uri)));
}

/** Copies the files into a folder that the user picks. False when they pick none. */
export async function saveArrivals(files: Arrival[]): Promise<boolean> {
  if (Platform.OS === "web") {
    for (const { name, uri } of files) {
      const link = Object.assign(document.createElement("a"), { href: uri, download: name });
      link.click();
    }
    return true;
  }
  if (!chosen) {
    step("asking for a folder");
    try {
      chosen = await Directory.pickDirectoryAsync();
    } catch {
      return false;
    }
  }
  try {
    // Made once, because Android would make another one with a number for each file.
    const made = new Map<string, Directory>([["", chosen]]);
    for (const { name, uri, within } of files) {
      let folder = chosen;
      let path = "";
      for (const part of within) {
        path += `/${part}`;
        folder = made.get(path) ?? folder.createDirectory(part);
        made.set(path, folder);
      }
      await copy(new File(uri), name, folder);
    }
    step("saved");
  } catch (reason) {
    // The folder may be gone or read-only, so ask again next time.
    chosen = undefined;
    throw reason;
  }
  return true;
}

async function copy(from: File, name: string, folder: Directory) {
  // Android itself picks another name when this one is taken.
  const to = folder.createFile(name, from.type || "application/octet-stream");
  try {
    const input = from.open(FileMode.ReadOnly);
    try {
      const output = to.open(FileMode.WriteOnly);
      try {
        for (;;) {
          const piece = await input.readBytes(COPY);
          if (!piece.length) break;
          await output.writeBytes(piece);
        }
      } finally {
        output.close();
      }
    } finally {
      input.close();
    }
  } catch (reason) {
    to.delete();
    throw reason;
  }
}

export function discard(files: Arrival[]) {
  for (const { uri } of files) {
    if (Platform.OS === "web") URL.revokeObjectURL(uri);
    else {
      const file = new File(uri);
      if (file.exists) file.delete();
    }
  }
}
