import { latestRelease } from "./api";

export const RELEASES = "https://github.com/rijulsoni/nexus/releases/latest";
const UPDATES = "nexus.updates";
const DAY = 24 * 60 * 60_000;
/** `at` is when it was last asked, and `latest` what was found then. */
type Updates = { on: boolean; at: number; latest?: string };

export function readUpdates(): Updates {
  const nothing = { on: false, at: 0 };
  try {
    return { ...nothing, ...JSON.parse(localStorage.getItem(UPDATES) ?? "{}") };
  } catch {
    return nothing;
  }
}
const write = (more: Partial<Updates>) => localStorage.setItem(UPDATES, JSON.stringify({ ...readUpdates(), ...more }));
export const keepUpdates = (on: boolean) => write({ on });

/** Whether version `a` comes after `b`. Both look like 1.2.3. */
export function isNewer(a: string, b: string): boolean {
  const parts = (version: string) => version.replace(/^v/, "").split(/[.+-]/).slice(0, 3).map((part) => Number(part) || 0);
  const [left, right] = [parts(a), parts(b)];
  const at = left.findIndex((part, index) => part !== (right[index] ?? 0));
  return at >= 0 && left[at] > (right[at] ?? 0);
}

/** The latest version if it is newer than `mine`. This asks GitHub. */
export async function checkUpdates(mine: string): Promise<string | undefined> {
  const latest = await latestRelease();
  write({ at: Date.now(), latest: latest ?? undefined });
  return known(mine);
}
/** What was found the last time, without asking. */
export function known(mine: string): string | undefined {
  const { latest } = readUpdates();
  return latest && isNewer(latest, mine) ? latest.replace(/^v/, "") : undefined;
}
export const isDue = () => readUpdates().on && Math.abs(Date.now() - readUpdates().at) > DAY;
