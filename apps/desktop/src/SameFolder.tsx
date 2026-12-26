import { useState } from "react";
import { api, type Same } from "./api";
import { ErrorNote } from "./ui";

const files = (count: number) => (count === 1 ? "1 file" : `${count} files`);

function said(same: Same, name: string) {
  if (same.held) return `Waits for your answer about ${files(same.held)}`;
  if (same.problem) return same.problem;
  switch (same.state) {
    case "reading":
      return "Reading the files here";
    case "away":
      return "Goes on once the computers are connected";
    case "alone":
      return `Now choose a folder for this computer in NEXUS on ${name}`;
    case "working":
      return `Getting ${same.name ?? "files"}${same.left ? `, ${same.left} more to go` : ""}`;
    case "same":
      return `${files(same.count)}, the same on both`;
  }
}

/** A folder that both computers keep the same. Someone chooses one on each side. */
export function SameLine(props: { peer: string; name: string; same?: Same; refresh: () => Promise<void> }) {
  const { peer, name, same, refresh } = props;
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError(undefined);
    await action().catch((reason) => setError(String(reason)));
    await refresh();
    setBusy(false);
  }
  return (
    <>
      <div className="line">
        <span className="stack">
          <strong>Same folder on both</strong>
          <small role="status" className={same?.problem ? "bad" : undefined}>
            {same ? said(same, name) : "What changes in it here changes there too, and the other way round"}
          </small>
        </span>
        {same ? (
          <button disabled={busy} title="Both folders stay as they are" onClick={() => void run(() => api.sameStop(peer))}>
            Stop
          </button>
        ) : (
          <button disabled={busy} onClick={() => void run(() => api.sameChoose(peer))}>
            Choose folder…
          </button>
        )}
      </div>
      {same && (
        <div className="line">
          <span className="stack">
            <small title={same.folder}>{same.folder}</small>
            {same.skipped > 0 && (
              <small>{files(same.skipped)} left out: links, or names that not every system can have</small>
            )}
          </span>
          <button className="quiet" onClick={() => void run(() => api.sameShow(peer, false))}>Show</button>
          <button className="quiet" title="Files that were replaced or deleted from the other side" onClick={() => void run(() => api.sameShow(peer, true))}>
            Old versions
          </button>
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
    </>
  );
}

/** Much was deleted on the other side, which may be a mistake. */
export function SameBar(props: { all: Same[]; nameOf: (peer: string) => string; refresh: () => Promise<void> }) {
  const [error, setError] = useState<string>();
  const held = props.all.filter((same) => same.held > 0);
  if (!held.length) return null;
  const answer = (peer: string, remove: boolean) =>
    void api.sameAnswer(peer, remove).then(props.refresh, (reason) => setError(String(reason)));
  return (
    <section className="card files" aria-label="Same folder">
      {held.map((same) => (
        <div className="line" key={same.peer}>
          <span className="grow" role="status">
            {files(same.held)} in your shared folder {same.held === 1 ? "was" : "were"} deleted on <b>{props.nameOf(same.peer)}</b>. Delete them here too?
          </span>
          <button onClick={() => answer(same.peer, false)}>Bring them back</button>
          <button className="danger" title="They move to Old versions" onClick={() => answer(same.peer, true)}>Delete here too</button>
        </div>
      ))}
      <ErrorNote>{error}</ErrorNote>
    </section>
  );
}
