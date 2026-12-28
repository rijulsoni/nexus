import { useCallback, useEffect, useRef, useState } from "react";
import { api, compact, onApproval, type Nearby, type Paired, type Question } from "./api";
import { ErrorNote, Laptop, Modal, Thumb } from "./ui";

export type PairTarget = { name: string; address: string };
type Step = "find" | "reaching" | "approve" | "finishing" | "stopped";

const TITLES: Record<Step, string> = {
  find: "Pair a computer",
  reaching: "Reaching the other computer",
  approve: "Same number on both screens?",
  finishing: "Now press Yes on the other computer",
  stopped: "Not paired",
};

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** Only one attempt can run, so the next one waits for the end of the last. */
let running: Promise<unknown> | undefined;
async function stop() {
  while (running) {
    await api.cancelPair();
    await Promise.race([running, pause(200)]);
  }
}
async function attempt(address: string | null): Promise<Paired> {
  const pairing = api.pair(address);
  const ended = pairing.then(
    () => {},
    () => {},
  );
  running = ended;
  void ended.then(() => {
    if (running === ended) running = undefined;
  });
  return pairing;
}

function explain(reason: string, address: string | null) {
  if (reason.includes("did not answer"))
    return `Nothing answered at ${address}. Press “Pair a computer” on the other computer too, then try again.`;
  if (reason.includes("same version")) return "The other computer has a different version of NEXUS. Install the same one on both.";
  if (reason.includes("other device did not")) return "The other computer didn’t confirm the number.";
  if (reason.includes("on this device")) return "You didn’t confirm the number, so nothing was trusted.";
  return `Couldn’t pair: ${reason}.`.replace(/\.\.$/, ".");
}

/** Both computers have this open. Either one picks the other, then both show the same number. */
export function PairDialog(props: {
  mine: string;
  ip: string | null;
  target: PairTarget;
  onClose: () => void;
  /** `called` on the computer that picked the other one, which also connects. */
  onPaired: (fingerprint: string, name: string, address: string, called: boolean) => void;
}) {
  const [step, setStep] = useState<Step>("find");
  const [name, setName] = useState(props.target.name);
  const [address, setAddress] = useState("");
  const [found, setFound] = useState<Nearby[]>([]);
  const [question, setQuestion] = useState<Question>();
  const [error, setError] = useState<string>();
  const other = question?.name || name || "the other computer";
  const turn = useRef(0);
  const done = useRef(props.onPaired);
  done.current = props.onPaired;

  /** Without an address, waits for the other computer to pick this one. */
  const run = useCallback(async (to: string | null) => {
    const mine = ++turn.current;
    setStep(to ? "reaching" : "find");
    await stop();
    if (mine !== turn.current) return;
    try {
      const paired = await attempt(to);
      if (mine !== turn.current) return;
      // Pairing and sessions use different ports, so keep only the host.
      const host = to ? to.replace(/^([^:]+):\d+$/, "$1") : paired.address;
      done.current(compact(paired.fingerprint), paired.name, host, to !== null);
    } catch (reason) {
      if (mine !== turn.current) return;
      setError(explain(String(reason), to));
      setQuestion(undefined);
      if (to) void run(null);
      else setStep("stopped");
    }
  }, []);

  useEffect(() => {
    const silence = onApproval((next) => {
      setQuestion(next);
      setError(undefined);
      setStep("approve");
    });
    void run(props.target.address || null);
    return () => {
      silence();
      turn.current++;
      void stop();
    };
    // The target stays the same while this is open.
  }, []);

  const finding = step === "find";
  useEffect(() => {
    if (!finding) return;
    let open = true;
    void (async () => {
      while (open) {
        const now = await api.discover().catch(() => []);
        if (!open) return;
        setFound((before) => [...before.filter((old) => !now.some((device) => device.name === old.name)), ...now]);
        await pause(1000);
      }
    })();
    return () => {
      open = false;
    };
  }, [finding]);

  function pick(to: string, called: string) {
    setError(undefined);
    setName(called);
    void run(to);
  }

  function answer(approve: boolean) {
    setStep("finishing");
    void api.answerPair(approve);
  }

  const others = found.filter((device) => device.address !== props.ip);
  return (
    <Modal title={TITLES[step]} onClose={props.onClose}>
      {finding && (
        <>
          <p className="muted">
            Open NEXUS on the other computer and press “Pair a computer” there too. Then pick it here, or pick this one there.
          </p>
          <ErrorNote>{error}</ErrorNote>
          <div aria-live="polite">
            {others.map((device) => (
              <div className="device" key={device.name}>
                <Thumb />
                <span className="stack grow">
                  <strong>{device.name}</strong>
                  <small>{device.address}</small>
                </span>
                <button className="primary" onClick={() => pick(device.address, device.name)}>
                  Pair
                </button>
              </div>
            ))}
            {others.length === 0 && <p className="muted pad">Looking for it…</p>}
          </div>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (address.trim()) pick(address.trim(), "");
            }}
          >
            <label className="field">
              Not in the list? Enter its address
              <input
                value={address}
                placeholder="192.168.1.20"
                spellCheck={false}
                autoCapitalize="off"
                onChange={(event) => setAddress(event.target.value)}
              />
            </label>
            <p className="muted">This computer’s address is {props.ip ?? "missing, because it has no network"}.</p>
            <footer>
              <button type="button" onClick={props.onClose}>
                Cancel
              </button>
              <button disabled={!address.trim()}>Pair by address</button>
            </footer>
          </form>
        </>
      )}

      {(step === "reaching" || step === "finishing") && (
        <div aria-live="polite">
          <div className="duo">
            <Laptop fingerprint={props.mine} />
            <span className="flow moving" />
            <Laptop fingerprint={props.mine} dim={step === "reaching"} />
          </div>
          <p className="muted center">
            {step === "reaching" ? `Trying ${other}.` : `Waiting for the answer on ${other}.`}
          </p>
          <footer>
            <button onClick={props.onClose}>Cancel</button>
          </footer>
        </div>
      )}

      {step === "approve" && question && (
        <>
          <p className="muted">{other} should show this number right now. If it does, the two trust each other and connect.</p>
          <p className="number" aria-label={question.code.split("").join(" ")}>
            {question.code.slice(0, 3)} {question.code.slice(3)}
          </p>
          <footer>
            <button onClick={() => answer(false)}>No, it’s different</button>
            <button className="primary" onClick={() => answer(true)}>
              Yes, the same
            </button>
          </footer>
        </>
      )}

      {step === "stopped" && (
        <>
          <ErrorNote>{error}</ErrorNote>
          <footer>
            <button onClick={props.onClose}>Close</button>
            <button
              className="primary"
              onClick={() => {
                setError(undefined);
                void run(null);
              }}
            >
              Try again
            </button>
          </footer>
        </>
      )}
    </Modal>
  );
}
