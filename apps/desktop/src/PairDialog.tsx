import { useEffect, useRef, useState } from "react";
import { api, compact, isFingerprint, onApproval } from "./api";
import { CopyButton, ErrorNote, Fingerprint } from "./ui";

export type PairTarget = { name: string; address: string };
type Step = "details" | "connecting" | "approve" | "finishing";

export function PairDialog(props: {
  mine: string;
  ip: string | null;
  target: PairTarget;
  onClose: () => void;
  onPaired: (fingerprint: string, name: string, address: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [step, setStep] = useState<Step>("details");
  const [connect, setConnect] = useState(Boolean(props.target.address));
  const [address, setAddress] = useState(props.target.address);
  const [name, setName] = useState(props.target.name);
  const [theirs, setTheirs] = useState("");
  const [received, setReceived] = useState("");
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
    return onApproval((fingerprint) => {
      setReceived(fingerprint);
      setStep("approve");
    });
  }, []);

  const own = compact(theirs) === compact(props.mine);
  const ready = isFingerprint(theirs) && !own && (!connect || address.trim() !== "");
  const fieldError = own
    ? "That is this computer’s fingerprint. Paste the one shown on the other computer."
    : theirs && !isFingerprint(theirs)
      ? `A fingerprint has 64 characters, 0–9 and A–F. This has ${compact(theirs).length}.`
      : undefined;

  async function start() {
    setError(undefined);
    setStep("connecting");
    try {
      await api.pair(connect ? address.trim() : null, compact(theirs));
      // Pairing and sessions use different ports, so keep only the host.
      const host = connect ? address.trim().replace(/^([^:]+):\d+$/, "$1") : "";
      props.onPaired(compact(theirs), name.trim(), host);
    } catch (reason) {
      setError(`Couldn’t pair: ${reason}`);
      setStep("details");
    }
  }

  function answer(approve: boolean) {
    setStep("finishing");
    void api.answerPair(approve);
  }

  function close() {
    if (step !== "details") void api.cancelPair();
    props.onClose();
  }

  return (
    <dialog
      ref={dialog}
      aria-labelledby="pair-title"
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
    >
      {step === "details" && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (ready) void start();
          }}
        >
          <h2 id="pair-title">Pair a computer</h2>
          <p className="muted">
            Open NEXUS on both computers. Each one needs the other’s fingerprint, sent through
            something you already trust, such as a call or a chat with yourself.
          </p>
          <section className="well">
            <div className="row">
              <strong>This computer’s fingerprint</strong>
              <CopyButton value={props.mine} label="Copy" />
            </div>
            <Fingerprint value={props.mine} />
          </section>
          <label className="field">
            Other computer’s fingerprint
            <textarea
              rows={2}
              value={theirs}
              spellCheck={false}
              autoCapitalize="off"
              aria-invalid={Boolean(fieldError)}
              aria-describedby="fingerprint-error"
              onChange={(event) => setTheirs(event.target.value)}
            />
          </label>
          <div id="fingerprint-error">
            <ErrorNote>{fieldError}</ErrorNote>
          </div>
          <label className="field">
            Name for it
            <input
              value={name}
              maxLength={64}
              placeholder="Office PC"
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <fieldset>
            <legend>Which side starts?</legend>
            <label className="choice">
              <input type="radio" checked={!connect} onChange={() => setConnect(false)} />
              <span>
                <strong>Wait here</strong>
                <small>
                  The other computer connects to {props.ip ?? "this computer’s address"}
                </small>
              </span>
            </label>
            <label className="choice">
              <input type="radio" checked={connect} onChange={() => setConnect(true)} />
              <span>
                <strong>Connect from here</strong>
                <small>The other computer must already be waiting</small>
              </span>
            </label>
          </fieldset>
          {connect && (
            <label className="field">
              Other computer’s address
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
            <button type="button" onClick={close}>
              Cancel
            </button>
            <button className="primary" disabled={!ready}>
              {connect ? "Connect" : "Wait for it"}
            </button>
          </footer>
        </form>
      )}
      {(step === "connecting" || step === "finishing") && (
        <div aria-live="polite">
          <h2 id="pair-title">
            {step === "finishing"
              ? "Waiting for the other computer"
              : connect
                ? "Connecting"
                : "Waiting for the other computer"}
          </h2>
          <p className="muted">
            {step === "finishing"
              ? "Approve on that screen too."
              : connect
                ? `Trying ${address.trim()}.`
                : `On the other computer, choose Connect from here and enter ${props.ip ?? "this computer’s address"}. This stops after two minutes.`}
          </p>
          <div className="progress" />
          <footer>
            <button onClick={close}>Cancel</button>
          </footer>
        </div>
      )}
      {step === "approve" && (
        <div>
          <h2 id="pair-title">Trust {name.trim() || "this computer"}?</h2>
          <p className="muted">
            It matches the fingerprint you entered. Check it against the other screen once more.
          </p>
          <section className="well">
            <Fingerprint value={received} />
          </section>
          <footer>
            <button onClick={() => answer(false)}>Don’t trust</button>
            <button className="primary" onClick={() => answer(true)}>
              Trust this computer
            </button>
          </footer>
        </div>
      )}
    </dialog>
  );
}
