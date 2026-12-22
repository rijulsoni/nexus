import { sha256 } from "@noble/hashes/sha2.js";
import { uuid } from "expo";

// 32 secret bytes for the handshake. expo-crypto's native module was not found when run
// on a phone in Expo Go, so this uses Expo core's UUIDs, which come from the system's secure
// generator. Each carries 122 random bits; four give 488, hashed down to 256.
export function randomSecret(): Uint8Array<ArrayBuffer> {
  const ids = Array.from({ length: 4 }, () => uuid.v4()).join("");
  return new Uint8Array(sha256(new TextEncoder().encode(ids)));
}
