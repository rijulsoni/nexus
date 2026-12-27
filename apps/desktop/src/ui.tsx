import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { compact } from "./api";

const ICONS = {
  screen: "M3 4h18v12H3zM9 20h6M12 16v4",
  mouse: "M5 3l14 8-6 2-3 6z",
  folder: "M3 6h6l2 3h10v10H3z",
  file: "M6 3h8l4 4v14H6zM14 3v4h4",
  chat: "M4 5h16v11H10l-4 4v-4H4z",
  camera: "M3 7h12v10H3zM15 11l6-3v8l-6-3",
  power: "M12 3v8M7 6a8 8 0 1 0 10 0",
  back: "M15 5l-7 7 7 7",
  up: "M12 19V5M6 11l6-6 6 6",
  sound: "M4 9v6h4l5 4V5L8 9zM17 9a4 4 0 0 1 0 6",
  silent: "M4 9v6h4l5 4V5L8 9zM17 9.5l5 5M22 9.5l-5 5",
  full: "M4 9V4h5M20 15v5h-5M15 4h5v5M9 20H4v-5",
  star: "M12 4l2.4 5 5.6.7-4.1 3.9 1 5.5-4.9-2.7-4.9 2.7 1-5.5L4 9.7l5.6-.7z",
  phone: "M7 2h10v20H7zM11 18.5h2",
  history: "M12 3a9 9 0 1 1-8.5 6M3 4v5h5M12 7.5V12l3.5 2",
  pulse: "M2 12h4l3-8 5 16 3-8h5",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5",
  plus: "M12 5v14M5 12h14",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16.2 16.2 21 21",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  swap: "M4 8h15M15 4l4 4-4 4M20 16H5M9 12l-4 4 4 4",
  close: "M6 6l12 12M18 6 6 18",
};
export type IconName = keyof typeof ICONS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className={name === "more" ? "icon dots" : "icon"} viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICONS[name]} />
    </svg>
  );
}

/** The colour of a computer, what is legible on it, and a deeper one with its own. */
const FIELDS = [
  ["#2456e6", "#ffffff", "#173ba8", "#ffffff"],
  ["#f26a3d", "#141414", "#141414", "#ffffff"],
  ["#b8325a", "#ffffff", "#861f3f", "#ffffff"],
  ["#ffc83a", "#141414", "#141414", "#ffffff"],
  ["#bfe3cf", "#141414", "#14523a", "#ffffff"],
];

/** Taken from the fingerprint, so a computer has the same colour everywhere. It is decoration:
 *  people compare the full fingerprint when they pair. */
export function colours(fingerprint?: string): CSSProperties {
  if (!fingerprint) return {};
  const number = parseInt(compact(fingerprint).slice(0, 2), 16) || 0;
  const [field, on, deep, onDeep] = FIELDS[number % FIELDS.length];
  return { "--field": field, "--on-field": on, "--deep": deep, "--on-deep": onDeep } as CSSProperties;
}

export function Laptop(props: { fingerprint?: string; dim?: boolean }) {
  return (
    <div className={props.dim ? "laptop dim" : "laptop"} style={colours(props.fingerprint)}>
      <div className="lid">
        <div className="display" />
      </div>
      <div className="base" />
    </div>
  );
}

export function Thumb({ fingerprint, icon = "screen" }: { fingerprint?: string; icon?: IconName }) {
  return (
    <span className={fingerprint ? "thumb" : "thumb plain"} style={colours(fingerprint)} aria-hidden="true">
      <Icon name={icon} />
    </span>
  );
}

/** A computer on a desk. Its screen is dark while there is no connection. */
export function Desk({ on }: { on: boolean }) {
  return (
    <svg className="drawing" viewBox="0 0 440 330" preserveAspectRatio="xMidYMax meet" aria-hidden="true">
      <ellipse cx="220" cy="308" rx="190" ry="13" fill="#00000038" />
      <path d="M180 236h80l12 60H168z" fill="#c9d3ea" />
      <path d="M180 236h80l4 20H176z" fill="#8fa0c8" />
      <rect x="138" y="292" width="164" height="14" rx="7" fill="#eef2fb" />
      <rect x="34" y="14" width="372" height="232" rx="16" fill="#10131c" />
      {on ? (
        <>
          <rect x="44" y="24" width="352" height="212" rx="8" fill="#ffc83a" />
          <circle cx="318" cy="84" r="30" fill="#fff4cf" />
          <path d="M44 176c60-52 118-54 176-14s116 34 176-22v88a8 8 0 0 1-8 8H52a8 8 0 0 1-8-8z" fill="#f26a3d" />
          <path d="M44 206c70-34 130-30 190-8s110 18 162-12v42a8 8 0 0 1-8 8H52a8 8 0 0 1-8-8z" fill="#b8325a" />
          <rect x="72" y="52" width="166" height="112" rx="8" fill="#fff" />
          <path d="M72 60a8 8 0 0 1 8-8h150a8 8 0 0 1 8 8v12H72z" fill="#dfe5f3" />
          <rect x="86" y="86" width="92" height="9" rx="4" fill="#2456e6" />
          <path d="M89 107.5h130M89 121.5h112M89 135.5h124" stroke="#c5ccdb" strokeWidth="7" strokeLinecap="round" />
        </>
      ) : (
        <>
          <rect x="44" y="24" width="352" height="212" rx="8" fill="#262a36" />
          <path d="M44 32a8 8 0 0 1 8-8h150L92 236H52a8 8 0 0 1-8-8z" fill="#2f3443" />
        </>
      )}
    </svg>
  );
}

/** Sixteen groups in a fixed grid, so two people can compare them row by row. */
export function Fingerprint({ value }: { value: string }) {
  const groups = compact(value).match(/.{4}/g) ?? [];
  return (
    <div className="fingerprint" aria-label={`Fingerprint ${groups.join(" ")}`}>
      {groups.map((group, i) => (
        <span key={i} aria-hidden="true">
          {group}
        </span>
      ))}
    </div>
  );
}

export function CopyButton(props: { value: string; label: string; className?: string }) {
  const [result, setResult] = useState<string>();
  useEffect(() => {
    if (!result) return;
    const timer = setTimeout(() => setResult(undefined), 1800);
    return () => clearTimeout(timer);
  }, [result]);
  return (
    <button
      type="button"
      className={props.className}
      onClick={() =>
        navigator.clipboard.writeText(props.value).then(
          () => setResult("Copied"),
          () => setResult("Couldn’t copy"),
        )
      }
    >
      {result ?? props.label}
    </button>
  );
}

export function Switch(props: {
  label: string;
  hint: string;
  on: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <label className="line">
      <span className="stack">
        <strong>{props.label}</strong>
        <small>{props.hint}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={props.on}
        disabled={props.disabled}
        onChange={(event) => props.onChange(event.target.checked)}
      />
    </label>
  );
}

/** How to let NEXUS show the screen of this Mac. */
export function ScreenSteps() {
  return (
    <ol className="allow">
      <li>
        Open settings and find <b>Screen & System Audio Recording</b>.
      </li>
      <li>
        Turn on <b>NEXUS</b>. If it is missing, add it with <b>+</b>.
      </li>
      <li>
        If macOS wants to quit NEXUS, let it. Then the other computer has to connect and ask again.
      </li>
    </ol>
  );
}

/** How to let NEXUS control this Mac, which macOS 27.3 moved to another setting. */
export function AllowSteps({ split, last }: { split: boolean; last: string }) {
  return (
    <ol className="allow">
      <li>
        Open settings and find <b>{split ? "System & App Protection Override" : "Accessibility"}</b>.
      </li>
      {split ? (
        <>
          <li>
            If NEXUS is already in the list, remove it with <b>−</b>.
          </li>
          <li>
            Click <b>+</b>, pick NEXUS, then <b>Override System Protections</b>. “Choose Apps” is
            not enough.
          </li>
        </>
      ) : (
        <li>
          Turn on <b>NEXUS</b>. If it is already on, turn it off and on again.
        </li>
      )}
      <li>{last}</li>
    </ol>
  );
}

export function ErrorNote({ children }: { children?: string }) {
  return children ? (
    <p className="error" role="alert">
      {children}
    </p>
  ) : null;
}

export function Modal(props: { title: string; onClose: () => void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-label={props.title}
      onCancel={(event) => {
        event.preventDefault();
        props.onClose();
      }}
    >
      <header>
        <h2>{props.title}</h2>
        <button type="button" className="round" aria-label="Close" onClick={props.onClose}>
          <Icon name="close" />
        </button>
      </header>
      {props.children}
    </dialog>
  );
}
