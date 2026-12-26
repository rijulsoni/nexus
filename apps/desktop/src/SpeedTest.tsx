import { useState } from "react";
import { api, type Speed } from "./api";
import { ErrorNote } from "./ui";

/** What the numbers mean for whoever finds something slow. */
function verdict({ up, down, quiet, busy, lost }: Speed): string {
  if (lost > 0.02) return "Some of it gets lost on the way, which is mostly weak Wi-Fi. Go closer to the router or use a cable.";
  if (Math.min(up, down) < 10) return "The network is slow. Go closer to the router, use a cable, or choose Data saver when you view the screen.";
  if (quiet > 40) return "The way between the computers is long, so everything answers a little late. The speed itself is good.";
  if (busy - quiet > 100) return "The network gets slow to answer when a lot is sent. Sending files may disturb the screen.";
  return "The network is fast enough. If something is slow, one of the two computers is busy.";
}
const rate = (value: number) => (value < 10 ? value.toFixed(1) : Math.round(value).toLocaleString());

/** Measures the connection to another computer, and says what is slow. */
export function SpeedTest({ peer }: { peer: string }) {
  const [running, setRunning] = useState(false);
  const [found, setFound] = useState<Speed>();
  const [error, setError] = useState<string>();
  async function run() {
    setRunning(true);
    setFound(undefined);
    setError(undefined);
    try {
      setFound(await api.speedTest(peer));
    } catch (reason) {
      setError(`Couldn’t measure: ${String(reason).replace(/\.$/, "")}.`);
    }
    setRunning(false);
  }
  return (
    <>
      <div className="line">
        <span className="stack">
          <strong>Connection test</strong>
          <small role="status">
            {running ? "This takes a few seconds." : found ? verdict(found) : "Finds out what is slow. Uses up to 100 MB of data"}
          </small>
        </span>
        <button disabled={running} onClick={() => void run()}>
          {running ? "Testing…" : found ? "Test again" : "Test"}
        </button>
      </div>
      {found && (
        <dl className="numbers">
          <div>
            <dt>To there</dt>
            <dd>{rate(found.up)} <small>Mbit/s</small></dd>
          </div>
          <div>
            <dt>From there</dt>
            <dd>{rate(found.down)} <small>Mbit/s</small></dd>
          </div>
          <div>
            <dt>Delay</dt>
            <dd>{found.quiet.toFixed(found.quiet < 10 ? 1 : 0)} <small>ms</small></dd>
          </div>
        </dl>
      )}
      <ErrorNote>{error}</ErrorNote>
    </>
  );
}
