import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { follow, Player } from "./screen";

/** The screen of another computer, used as if one sat in front of it. */
export function Viewer(props: { peer: string; name: string; onClose: () => void }) {
  const { peer, name } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [state, setState] = useState<"asking" | "starting" | "shown" | "over">("asking");
  const [reason, setReason] = useState<string>();

  useEffect(() => {
    if (!canvas.current) return;
    let current = true;
    let started = false;
    let release: (() => void) | undefined;
    const over = (why?: string) => {
      if (!current) return;
      current = false;
      release?.();
      setReason(why);
      setState("over");
    };
    const player = new Player(
      canvas.current,
      () => {
        if (!current || release || !canvas.current) return;
        setState("shown");
        release = follow(canvas.current);
      },
      (why) => {
        void api.controlLeave();
        over(`the picture could not be shown: ${why}`);
      },
    );
    // Later, because development mounts everything twice and only the second time counts.
    const start = setTimeout(() => {
      started = true;
      api.screenStart(peer, (message) => current && player.add(message)).catch((why) => over(String(why)));
    });
    const timer = setInterval(() => {
      if (!started) return;
      void api.controlStatus().then(({ outgoing, note }) => {
        if (outgoing?.peer === peer && outgoing.screen) {
          if (outgoing.granted) setState((now) => (now === "asking" ? "starting" : now));
        } else {
          over(note?.peer === peer ? note.text : undefined);
        }
      }, () => {});
    }, 700);
    return () => {
      current = false;
      clearTimeout(start);
      clearInterval(timer);
      release?.();
      player.close();
      if (started) void api.controlLeave();
    };
  }, [peer]);

  const title = {
    asking: `Asking ${name}`,
    starting: "Waiting for the picture",
    shown: name,
    over: "Not connected to the screen",
  }[state];
  const detail = {
    asking: "Press Allow there. The question stays open for a minute.",
    starting: "This takes a moment.",
    shown: "",
    over: reason ? reason[0].toUpperCase() + reason.slice(1).replace(/\.$/, "") + "." : "It has ended.",
  }[state];

  return (
    <div className="viewer" role="dialog" aria-label={`Screen of ${name}`}>
      <header data-tauri-drag-region>
        <strong className="grow" data-tauri-drag-region>
          {name}
        </strong>
        <button onClick={props.onClose}>{state === "shown" ? "End" : "Close"}</button>
      </header>
      <div className="view">
        <canvas ref={canvas} tabIndex={0} className={state === "shown" ? undefined : "unseen"} aria-label={`Screen of ${name}`} />
        {state !== "shown" && (
          <div className="wait" role="status">
            <h2>{title}</h2>
            <p>{detail}</p>
          </div>
        )}
      </div>
    </div>
  );
}
