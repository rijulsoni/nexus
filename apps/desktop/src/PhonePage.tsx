import { useEffect, useMemo, useState } from "react";
import { encode } from "uqr";
import { api, type Phone } from "./api";
import { CopyButton, ErrorNote, Icon } from "./ui";

function QrCode({ text }: { text: string }) {
  const { path, size } = useMemo(() => {
    const { data, size } = encode(text, { ecc: "M", border: 2 });
    const path = data
      .flatMap((row, y) => row.map((on, x) => (on ? `M${x} ${y}h1v1h-1z` : "")))
      .join("");
    return { path, size };
  }, [text]);
  return (
    <svg className="qr" viewBox={`0 0 ${size} ${size}`} role="img" aria-label="QR code for your phone">
      <path d={path} shapeRendering="crispEdges" />
    </svg>
  );
}

export function PhonePage(props: { phone: Phone; setPhone: (phone: Phone) => void }) {
  const { phone, setPhone } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  async function run(action: () => Promise<Phone>) {
    setBusy(true);
    setError(undefined);
    try {
      setPhone(await action());
    } catch (reason) {
      setError(`Couldn’t start: ${reason}`);
    }
    setBusy(false);
  }
  // Move on by itself once the user has given permission in System Settings.
  const waiting = phone.kind === "needsPermission" && !busy;
  useEffect(() => {
    if (!waiting) return;
    let current = true;
    const timer = setInterval(() => {
      api.phoneStart(false).then(
        (next) => current && next.kind !== "needsPermission" && setPhone(next),
        (reason) => current && setError(`Couldn’t start: ${reason}`),
      );
    }, 2000);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [waiting, setPhone]);

  const allow = () =>
    void run(async () => {
      // Asking first puts NEXUS in the list that the settings page offers.
      const next = await api.phoneStart(true);
      if (next.kind === "needsPermission") await api.openControlSettings();
      return next;
    });
  const start = () => void run(() => api.phoneStart(false));
  const stop = () =>
    void run(async () => {
      await api.phoneStop();
      return { kind: "off" };
    });

  return (
    <>
      <header className="page-head">
        <h1>Phone</h1>
      </header>
      <section className={phone.kind === "on" && phone.phone ? "stage live" : "stage"}>
        <div className="phone-stage">
          {phone.kind === "on" && !phone.phone ? (
            <QrCode text={phone.link} />
          ) : phone.kind === "needsPermission" ? (
            <ol className="allow">
              <li>
                Open settings and find{" "}
                <b>{phone.split ? "System & App Protection Override" : "Accessibility"}</b>.
              </li>
              {phone.split ? (
                <>
                  <li>
                    If NEXUS is already in the list, remove it with <b>−</b>.
                  </li>
                  <li>
                    Click <b>+</b>, pick NEXUS, then <b>Override System Protections</b>. “Choose
                    Apps” is not enough.
                  </li>
                </>
              ) : (
                <li>
                  Turn on <b>NEXUS</b>. If it is already on, turn it off and on again.
                </li>
              )}
              <li>Come back here. The code for your phone appears by itself.</li>
            </ol>
          ) : (
            <div className="handset">
              <Icon name="phone" />
            </div>
          )}
        </div>
        <div className="stage-foot">
          <div role="status">
            {phone.kind === "off" && (
              <>
                <h2>Use your phone as a trackpad and keyboard</h2>
                <p>It can also send photos and files here, and copy text both ways.</p>
              </>
            )}
            {phone.kind === "needsPermission" && (
              <>
                <h2>
                  {phone.limited
                    ? "macOS is blocking your phone’s taps and typing"
                    : "Allow NEXUS to control this Mac"}
                </h2>
                <p>
                  This gives NEXUS full control of this Mac. It uses that only for your phone.
                  Already allowed it? Reopen NEXUS.
                </p>
              </>
            )}
            {phone.kind === "on" && !phone.phone && (
              <>
                <h2>Scan this with the NEXUS app on your phone</h2>
                <p>Anyone who scans it can control this computer, so don’t share a picture of it.</p>
              </>
            )}
            {phone.kind === "on" && phone.phone && (
              <>
                <h2>{phone.phone} is in control</h2>
                <p>Stopping disconnects it. It will need a new code to come back.</p>
              </>
            )}
            <ErrorNote>{error}</ErrorNote>
          </div>
          {phone.kind === "off" && (
            <button className="primary" disabled={busy} onClick={start}>
              Connect a phone
            </button>
          )}
          {phone.kind === "needsPermission" && (
            <>
              <button className="quiet" onClick={() => void api.reopen()}>
                Reopen
              </button>
              <button className="primary" disabled={busy} onClick={allow}>
                Open settings
              </button>
            </>
          )}
          {phone.kind === "on" && !phone.phone && (
            <CopyButton className="quiet" value={phone.link} label="Copy link" />
          )}
          {phone.kind === "on" && (
            <button className="quiet" disabled={busy} onClick={stop}>
              Stop
            </button>
          )}
        </div>
      </section>
      <section className="card">
        {phone.kind === "on" && phone.phone && (
          <div className="line">
            {phone.sending ? (
              <>
                <span className="going">
                  Sending <b>{phone.sending.name}</b>
                  {phone.sending.waiting > 0 && `, ${phone.sending.waiting} more to go`}
                  <progress max={100} value={phone.sending.percent} aria-label="Sent so far" />
                </span>
                <button onClick={() => void api.stopSending()}>Stop sending</button>
              </>
            ) : (
              <>
                <span role="status">
                  {!phone.sent ? (
                    "Send files to the phone, or drop them on this window."
                  ) : phone.sent.error ? (
                    <>
                      <b>{phone.sent.name}</b> didn’t go: {phone.sent.error}
                    </>
                  ) : (
                    <>
                      <b>{phone.sent.name}</b> is on the phone
                    </>
                  )}
                </span>
                <button onClick={() => void api.sendToPhone().catch((e) => setError(String(e)))}>
                  Send files
                </button>
              </>
            )}
          </div>
        )}
        {phone.kind === "on" && phone.received && (
          <div className="line">
            <span>
              Received <b>{phone.received}</b> in Downloads
            </span>
            <button onClick={() => void api.showReceived().catch((e) => setError(String(e)))}>
              Show
            </button>
          </div>
        )}
        <div className="line">
          <span>Both must be on the same Wi-Fi.</span>
        </div>
        <div className="line">
          <span>It turns off when you quit NEXUS, and disconnects when this screen locks.</span>
        </div>
      </section>
    </>
  );
}
