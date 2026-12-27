import { useState } from "react";
import { api, type Later, type Power } from "./api";
import { NOT_ALLOWED } from "./Browse";
import { ErrorNote } from "./ui";

/** Each of them ends control from here, so say what comes after. */
const KINDS: Record<Power, { label: string; after: string; done: string; does: string }> = {
  lock: { label: "Lock", after: "Someone has to unlock it there before you can use it again.", done: "It is locking.", does: "locks" },
  sleep: { label: "Sleep", after: "You can’t wake it from here. Someone has to do that there.", done: "It is going to sleep.", does: "goes to sleep" },
  restart: {
    label: "Restart",
    after: "Afterwards someone has to log in there before you can connect again. Programs with unsaved work can hold it up.",
    done: "It is restarting. If it stays connected, a program there is holding it up.",
    does: "restarts",
  },
};
type When = "now" | "files" | "time";
const sentence = (text: string) => `${text[0].toUpperCase()}${text.slice(1).replace(/\.$/, "")}.`;
const forbidden = (name: string) => `First turn on “It may use this computer without asking” for this computer, in NEXUS on ${name}.`;

/** How many seconds until the clock here shows that time, today or tomorrow. */
export function secondsUntil(time: string, now = new Date()): number {
  const [hour, minute] = time.split(":").map(Number);
  const then = new Date(now);
  then.setHours(hour, minute, 0, 0);
  if (then <= now) then.setDate(then.getDate() + 1);
  return Math.min(24 * 60 * 60, Math.round((then.getTime() - now.getTime()) / 1000));
}

/** Locks another computer, puts it to sleep or restarts it, now or later. Without `peer` it is this one. */
export function PowerLine(props: { peer?: string; name: string }) {
  const { peer, name } = props;
  const [chosen, setChosen] = useState<Power>();
  const [when, setWhen] = useState<When>("now");
  const [time, setTime] = useState("23:00");
  const [moving, setMoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string>();
  const [error, setError] = useState<string>();

  function choose(what?: Power) {
    setChosen(what);
    setSaid(undefined);
    setError(undefined);
    setWhen(peer ? "now" : "time");
    if (what) void api.filesStatus().then((files) => setMoving(Boolean(files.incoming || files.outgoing)), () => {});
  }
  async function go(what: Power) {
    setBusy(true);
    try {
      if (when === "now" && peer) await api.powerAsk(peer, what);
      else await api.laterSet(peer ?? null, what, when === "files" ? null : secondsUntil(time));
      choose();
      setSaid(when === "now" ? KINDS[what].done : "It is planned. You can see and cancel it at the top of the window.");
    } catch (reason) {
      choose();
      setError(String(reason) === NOT_ALLOWED ? forbidden(name) : sentence(String(reason)));
    }
    setBusy(false);
  }

  return (
    <>
      {chosen ? (
        <div className="fix power-when" role="alert">
          <strong>{KINDS[chosen].label} {peer ? name : "this computer"}</strong>
          <small>
            {when === "now"
              ? KINDS[chosen].after
              : peer
                ? `Both computers have to stay on and connected until then. ${KINDS[chosen].after}`
                : "NEXUS has to stay open until then."}
          </small>
          <label>
            When
            <select value={when} onChange={(event) => setWhen(event.target.value as When)}>
              {peer && <option value="now">Now</option>}
              <option value="files" disabled={!moving}>{moving ? "When the files have arrived" : "When files have arrived (none on their way)"}</option>
              <option value="time">At a time</option>
            </select>
          </label>
          {when === "time" && (
            <input type="time" aria-label="Time" value={time} required onChange={(event) => setTime(event.target.value)} />
          )}
          <span className="grow" />
          <button disabled={busy} onClick={() => choose()}>Cancel</button>
          <button className="primary" disabled={busy || (when === "time" && !time)} onClick={() => void go(chosen)}>
            {when === "now" ? KINDS[chosen].label : "Plan it"}
          </button>
        </div>
      ) : (
        <div className="line power">
          <span className="stack">
            <strong>{peer ? "Power" : "Lock or sleep later"}</strong>
            <small role="status">{said ?? (peer ? `For ${name}, now or later` : "At a time, or when files have arrived")}</small>
          </span>
          {(Object.keys(KINDS) as Power[])
            // Programs here may still have unsaved work.
            .filter((what) => peer || what !== "restart")
            .map((what) => (
              <button key={what} onClick={() => choose(what)}>
                {KINDS[what].label}
              </button>
            ))}
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
    </>
  );
}

/** What is planned, so that nobody forgets it, and what did not work. */
export function LaterBar({ all, nameOf, refresh }: { all: Later[]; nameOf: (peer: string) => string; refresh: () => Promise<void> }) {
  if (!all.length) return null;
  const at = (left: number) => new Date(Date.now() + left * 1000).toLocaleTimeString(undefined, { timeStyle: "short" });
  return (
    <section className="card files" aria-label="Planned">
      {all.map((plan) => {
        const name = plan.peer ? nameOf(plan.peer) : "This computer";
        const { does } = KINDS[plan.what];
        return (
          <div className="line" key={plan.id}>
            <span role="status">
              {plan.failed
                ? plan.failed === NOT_ALLOWED
                  ? forbidden(name)
                  : `${name} was not told: ${plan.failed}.`
                : plan.left === null
                  ? `${name} ${does} when the files have arrived.`
                  : `${name} ${does} at ${at(plan.left)}.`}
            </span>
            <button onClick={() => void api.laterCancel(plan.id).then(refresh)}>{plan.failed ? "Close" : "Cancel"}</button>
          </div>
        );
      })}
    </section>
  );
}
