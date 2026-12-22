import * as DocumentPicker from "expo-document-picker";
import { File, FileMode } from "expo-file-system";
import * as ImagePicker from "expo-image-picker";
import { Platform } from "react-native";
import type { Source } from "./link";

type Picked = { uri: string; name: string; size?: number };
/** The most to load at once when a file cannot be read piece by piece. */
const WHOLE = 64 * 1024 * 1024;

/** Opens the phone's own picker, so the app never sees anything that was not chosen. */
export async function pick(kind: "photo" | "file"): Promise<Picked[]> {
  if (kind === "photo") {
    const result = await ImagePicker.launchImageLibraryAsync({
      mediaTypes: ["images", "videos"],
      allowsMultipleSelection: true,
      quality: 1,
    });
    return (result.assets ?? []).map((item, index) => ({
      uri: item.uri,
      name: item.fileName ?? `Photo ${index + 1}.${item.uri.split(".").pop() ?? "jpg"}`,
    }));
  }
  const result = await DocumentPicker.getDocumentAsync({
    multiple: true,
    // On Android the copy lands outside the folder that Expo Go lets this app read, so read
    // the chosen file itself. iPhones allow only the copy.
    copyToCacheDirectory: Platform.OS !== "android",
  });
  return (result.assets ?? []).map(({ uri, name, size }) => ({ uri, name, size }));
}

/** Reads a picked file from start to end, piece by piece, so that a long video never fills
 *  the memory. */
export async function openFile({ uri, name, size }: Picked): Promise<Source & { close: () => void }> {
  if (Platform.OS === "web") {
    const blob = await (await fetch(uri)).blob();
    const read = async (from: number, length: number) =>
      new Uint8Array(await blob.slice(from, from + length).arrayBuffer());
    return { name, size: blob.size, read, close: () => {} };
  }
  const file = new File(uri);
  const length = size ?? file.size;
  try {
    const handle = file.open(FileMode.ReadOnly);
    try {
      // Files from a cloud app may only come as a stream, which fails on the first read.
      let first: Uint8Array | undefined = await handle.readBytes(Math.min(length, 32 * 1024));
      if (length && !first.length) throw new Error("nothing to read");
      return {
        name,
        size: length,
        read: async (from, count) => {
          if (from === 0 && first) {
            const start = new Uint8Array(first.subarray(0, count));
            // Anything left over is read again from where it starts.
            if (first.length > count) handle.offset = count;
            first = undefined;
            return start;
          }
          return new Uint8Array(await handle.readBytes(count));
        },
        close: () => handle.close(),
      };
    } catch (reason) {
      handle.close();
      throw reason;
    }
  } catch {
    if (length > WHOLE) throw new Error(`This phone won’t let NEXUS read ${name}.`);
    const whole = await file.bytes().catch(() => {
      throw new Error(`This phone won’t let NEXUS read ${name}.`);
    });
    const read = async (from: number, count: number) =>
      new Uint8Array(whole.subarray(from, from + count));
    return { name, size: whole.length, read, close: () => {} };
  }
}
