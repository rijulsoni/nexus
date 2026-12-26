import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { compact } from "./api";

const ICONS = {
  devices: "M3 5h12v8H3zM1 16h12M17 9h5v10h-5z",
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
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICONS[name]} />
    </svg>
  );
}

const PALETTES = [
  ["#1fb58f", "#0d5c74", "#c8f56a"],
  ["#ff8a5c", "#b03060", "#ffd37a"],
  ["#4f8cff", "#283593", "#7ce7ff"],
  ["#e0588f", "#5b2a86", "#ffb38a"],
  ["#f2b134", "#c2452d", "#ffe9a8"],
  ["#38a3c7", "#1b4965", "#9df0d0"],
];

/** A picture drawn from the fingerprint, so each computer is easy to recognize. It is
 *  decoration: people compare the full fingerprint when they pair. */
function wallpaper(fingerprint?: string): CSSProperties {
  if (!fingerprint) return {};
  const byte = (i: number) => parseInt(compact(fingerprint).slice(i * 2, i * 2 + 2), 16) || 0;
  const [base, deep, light] = PALETTES[byte(0) % PALETTES.length];
  const at = (i: number) => `${Math.round((byte(i) / 255) * 100)}%`;
  return {
    backgroundColor: deep,
    backgroundImage: [
      `radial-gradient(circle at ${at(1)} ${at(2)}, ${light} 0%, transparent 42%)`,
      `radial-gradient(circle at ${at(3)} ${at(4)}, ${base} 0%, transparent 70%)`,
      `linear-gradient(${byte(5) * 1.4}deg, ${base}, ${deep})`,
    ].join(","),
  };
}

export function Laptop(props: { fingerprint?: string; dim?: boolean; children?: ReactNode }) {
  return (
    <div className={props.dim ? "laptop dim" : "laptop"}>
      <div className="lid">
        <div className="display" style={wallpaper(props.fingerprint)}>
          {props.children}
        </div>
      </div>
      <div className="base" />
    </div>
  );
}

export function Thumb({ fingerprint }: { fingerprint?: string }) {
  return <span className="thumb" style={wallpaper(fingerprint)} aria-hidden="true" />;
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
