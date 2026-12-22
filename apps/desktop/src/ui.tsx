import { useEffect, useState } from "react";
import { compact } from "./api";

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

export function CopyButton({ value, label }: { value: string; label: string }) {
  const [result, setResult] = useState<string>();
  useEffect(() => {
    if (!result) return;
    const timer = setTimeout(() => setResult(undefined), 1800);
    return () => clearTimeout(timer);
  }, [result]);
  return (
    <button
      onClick={() =>
        navigator.clipboard.writeText(value).then(
          () => setResult("Copied"),
          () => setResult("Couldn’t copy"),
        )
      }
    >
      {result ?? label}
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
    <label className="switch-row">
      <span>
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

export function ErrorNote({ children }: { children?: string }) {
  return children ? (
    <p className="error" role="alert">
      {children}
    </p>
  ) : null;
}
