import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { Place } from "./api";

type Shown =
  | { kind: "island"; name: string; screen: boolean; only: boolean; arrivals: number }
  | { kind: "away"; name: string; place: Place }
  | null;

/** How long the island stays open after the pointer arrives or touches it. Then it closes by itself,
 * even if the pointer is still there. */
const OPEN_FOR = 2500;
/** How long the island takes to close, before its window may shrink. */
const CLOSING = 600;

function initials(name: string) {
  const words = name.split(/\s+/).filter(Boolean);
  const letters = words.length > 1 ? words[0][0] + words[1][0] : name.slice(0, 2);
  return letters.toUpperCase();
}

/** Drawn over everything, in a window that never takes the keyboard. */
export function Overlay() {
  const [shown, setShown] = useState<Shown>(null);
  const [open, setOpen] = useState(false);
  const [touched, setTouched] = useState(0);

  useEffect(() => {
    document.documentElement.classList.add("overlay");
    const stop = listen<Shown>("overlay", (event) => setShown(event.payload));
    return () => void stop.then((unlisten) => unlisten());
  }, []);

  const arrivals = shown?.kind === "island" ? shown.arrivals : 0;
  useEffect(() => {
    if (!arrivals) return;
    setOpen(true);
    const timer = setTimeout(() => setOpen(false), OPEN_FOR);
    return () => clearTimeout(timer);
  }, [arrivals, touched]);

  // The window grows before the island opens, and shrinks once it has closed.
  useEffect(() => {
    if (!arrivals) return;
    if (open) {
      void invoke("overlay_fit", { open: true });
      return;
    }
    const timer = setTimeout(() => void invoke("overlay_fit", { open: false }), CLOSING);
    return () => clearTimeout(timer);
  }, [open, arrivals]);

  if (!shown) return null;

  if (shown.kind === "away") {
    return (
      <div className={`away ${shown.place}`}>
        <div className="edge" />
        <div className="note">
          <span className="live" />
          Mouse is on <b>{shown.name}</b>
        </div>
      </div>
    );
  }

  return (
    <div
      className={`island${open ? " open" : ""}${shown.screen ? " still" : ""}`}
      onMouseEnter={() => setTouched((count) => count + 1)}
    >
      <div className="mini">
        <span className="face">{initials(shown.name)}</span>
        <span className="live" />
      </div>
      <div className="full">
        <span className="face">{initials(shown.name)}</span>
        <span className="who">
          <b>{shown.name}</b> {shown.only ? "sees this screen" : "is in control"}
          <small>{shown.only ? "It can do nothing here" : shown.screen ? "Using this screen from a distance" : "Go back over the edge of the screen"}</small>
        </span>
        <kbd>Ctrl Alt Esc</kbd>
      </div>
    </div>
  );
}
