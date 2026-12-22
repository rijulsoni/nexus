import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Status = {
  name: string;
  platform: string;
  ip: string | null;
  visible: boolean;
  sessionPort: number | null;
  permissions: [string, string][];
};
export type Nearby = { name: string; address: string };
export type Timing = { samples: number; p50: number; p95: number };

/** True in a plain browser during development, where sample data stands in for Rust. */
export const isPreview = import.meta.env.DEV && !isTauri();

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (isPreview) return (await import("./preview")).call(command, args) as Promise<T>;
  return invoke<T>(command, args);
}

export const api = {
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
  pair: (address: string | null, fingerprint: string) =>
    call<string>("pair", { address, fingerprint }),
  answerPair: (approve: boolean) => call<void>("answer_pair", { approve }),
  cancelPair: () => call<void>("cancel_pair"),
};

/** Runs `handler` when both devices are connected and this one must approve. */
export function onApproval(handler: (fingerprint: string) => void): () => void {
  if (isPreview) {
    const on = (event: Event) => handler((event as CustomEvent<string>).detail);
    window.addEventListener("pair-approval", on);
    return () => window.removeEventListener("pair-approval", on);
  }
  const stop = listen<string>("pair-approval", (event) => handler(event.payload));
  return () => void stop.then((off) => off());
}

/** Fingerprints are compared without separators or case. */
export const compact = (value: string) => value.replace(/[\s:]/g, "").toUpperCase();
export const isFingerprint = (value: string) => /^[0-9A-F]{64}$/.test(compact(value));

/** Labels are local conveniences. Trust itself is keyed only by fingerprint, in Rust. */
export type Label = { name: string; address: string };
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
