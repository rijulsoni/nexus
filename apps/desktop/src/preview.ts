// Sample data for working on the UI in a browser. Never included in a production build.
const hex = (seed: number) =>
  Array.from({ length: 64 }, (_, i) => ((seed * (i + 3) * 7 + i * i) % 16).toString(16))
    .join("")
    .toUpperCase();
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const empty = new URLSearchParams(location.search).has("empty");

let name = "Preview Mac";
let mine: string | null = empty ? null : hex(5);
let peers = empty ? [] : [hex(11)];
let visible = false;
let listening = false;
let answer: ((ok: boolean) => void) | undefined;
let cancel: (() => void) | undefined;

export async function call(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
  await wait(120);
  switch (command) {
    case "status":
      return {
        name,
        platform: "macos / aarch64",
        ip: "192.0.2.10",
        visible,
        sessionPort: listening ? 49048 : null,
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
        await wait(1200);
        const reply = new Promise<boolean>((done) => (answer = done));
        window.dispatchEvent(new CustomEvent("pair-approval", { detail: args.fingerprint }));
        if (!(await reply)) throw "pairing was not approved on this device";
        await wait(600);
        const peer = String(args.fingerprint);
        if (!peers.includes(peer)) peers.push(peer);
        return peer;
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
