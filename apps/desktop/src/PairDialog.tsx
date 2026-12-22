import { useEffect, useState } from "react";
import { api, compact, isFingerprint, onApproval } from "./api";
import { CopyButton, ErrorNote, Fingerprint, Laptop, Modal } from "./ui";

export type PairTarget = { name: string; address: string };
type Step = "share" | "enter" | "side" | "working" | "approve" | "finishing";
const FORM: Step[] = ["share", "enter", "side"];

const TITLES: Record<Step, string> = {
  share: "Send this code to the other computer",
  enter: "Enter the other computer’s code",
  side: "Which computer waits?",
  working: "Looking for the other computer",
  approve: "Do the codes match?",
  finishing: "Approve on the other computer",
};

export function PairDialog(props: {
  mine: string;
  ip: string | null;
  target: PairTarget;
  onClose: () => void;
  onPaired: (fingerprint: string, name: string, address: string) => void;
}) {
  const [step, setStep] = useState<Step>("share");
  const [connect, setConnect] = useState(Boolean(props.target.address));
  const [address, setAddress] = useState(props.target.address);
  const [name, setName] = useState(props.target.name);
  const [theirs, setTheirs] = useState("");
  const [received, setReceived] = useState("");
  const [error, setError] = useState<string>();
  const here = props.ip ?? "this computer’s address";
  const other = name.trim() || "the other computer";

  useEffect(
    () =>
      onApproval((fingerprint) => {
        setReceived(fingerprint);
        setStep("approve");
      }),
    [],
  );

  const own = compact(theirs) === compact(props.mine);
  const valid = isFingerprint(theirs) && !own;
  const codeError = own
    ? "That’s this computer’s code. Paste the one shown on the other computer."
    : theirs && !valid
      ? `The code has 64 characters, 0–9 and A–F. This has ${compact(theirs).length}.`
      : undefined;

  async function start() {
    setError(undefined);
    setStep("working");
    try {
      await api.pair(connect ? address.trim() : null, compact(theirs));
      // Pairing and sessions use different ports, so keep only the host.
      const host = connect ? address.trim().replace(/^([^:]+):\d+$/, "$1") : "";
      props.onPaired(compact(theirs), name.trim(), host);
    } catch (reason) {
      setError(`Couldn’t pair: ${reason}.`.replace(/\.\.$/, "."));
      setStep("side");
    }
  }

  function answer(approve: boolean) {
    setStep("finishing");
    void api.answerPair(approve);
  }

  function close() {
    if (!FORM.includes(step)) void api.cancelPair();
    props.onClose();
  }

  const position = FORM.indexOf(step);
  return (
    <Modal title={TITLES[step]} onClose={close}>
      {position >= 0 && (
        <p className="steps">
          Step {position + 1} of 3
          <span aria-hidden="true">
            {FORM.map((item, i) => (
              <i key={item} className={i <= position ? "on" : undefined} />
            ))}
          </span>
        </p>
      )}

      {step === "share" && (
        <>
          <p className="muted">
            Open NEXUS on the other computer too. Send this code through something you already
            trust, like a message to yourself.
          </p>
          <div className="code">
            <Fingerprint value={props.mine} />
          </div>
          <footer>
            <CopyButton value={props.mine} label="Copy code" />
            <button className="primary" onClick={() => setStep("enter")}>
              Next
            </button>
          </footer>
        </>
      )}

      {step === "enter" && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (valid) setStep("side");
          }}
        >
          <label className="field">
            Code from the other computer
            <textarea
              rows={3}
              autoFocus
              value={theirs}
              spellCheck={false}
              autoCapitalize="off"
              aria-invalid={Boolean(codeError)}
              onChange={(event) => setTheirs(event.target.value)}
            />
          </label>
          <ErrorNote>{codeError}</ErrorNote>
          <label className="field">
            What do you call it?
            <input
              value={name}
              maxLength={64}
              placeholder="Office Mac"
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <footer>
            <button type="button" onClick={() => setStep("share")}>
              Back
            </button>
            <button className="primary" disabled={!valid}>
              Next
            </button>
          </footer>
        </form>
      )}

      {step === "side" && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void start();
          }}
        >
          <p className="muted">Start the waiting computer first, then connect from the other.</p>
          <div className="choices">
            <label>
              <input type="radio" checked={!connect} onChange={() => setConnect(false)} />
              <strong>This one waits</strong>
              <small>The other connects to {here}</small>
            </label>
            <label>
              <input type="radio" checked={connect} onChange={() => setConnect(true)} />
              <strong>This one connects</strong>
              <small>The other is already waiting</small>
            </label>
          </div>
          {connect && (
            <label className="field">
              Address shown on the other computer
              <input
                value={address}
                placeholder="192.168.1.20"
                spellCheck={false}
                onChange={(event) => setAddress(event.target.value)}
              />
            </label>
          )}
          <ErrorNote>{error}</ErrorNote>
          <footer>
            <button type="button" onClick={() => setStep("enter")}>
              Back
            </button>
            <button className="primary" disabled={connect && !address.trim()}>
              {connect ? "Connect" : "Start waiting"}
            </button>
          </footer>
        </form>
      )}

      {(step === "working" || step === "finishing") && (
        <div aria-live="polite">
          <div className="duo">
            <Laptop fingerprint={props.mine} />
            <span className="flow moving" />
            <Laptop fingerprint={compact(theirs)} dim={step === "working"} />
          </div>
          <p className="muted center">
            {step === "finishing"
              ? "Waiting for the answer on that screen."
              : connect
                ? `Trying ${address.trim()}.`
                : `On the other computer, choose “This one connects” and enter ${here}. This stops after two minutes.`}
          </p>
          <footer>
            <button onClick={close}>Cancel</button>
          </footer>
        </div>
      )}

      {step === "approve" && (
        <>
          <p className="muted">
            Compare this with the code on {other}. If every group matches, it’s safe to trust.
          </p>
          <div className="code">
            <Fingerprint value={received} />
          </div>
          <footer>
            <button onClick={() => answer(false)}>Don’t trust</button>
            <button className="primary" onClick={() => answer(true)}>
              They match, trust it
            </button>
          </footer>
        </>
      )}
    </Modal>
  );
}
