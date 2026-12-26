import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Folder } from "./api";
import { ErrorNote, Modal } from "./ui";

function size(bytes: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let at = 0;
  for (; bytes >= 1000 && at < units.length - 1; at++) bytes /= 1000;
  return `${bytes.toFixed(at > 1 && bytes < 100 ? 1 : 0)} ${units[at]}`;
}
const day = (seconds: number) => (seconds ? new Date(seconds * 1000).toLocaleDateString(undefined, { dateStyle: "medium" }) : "");
/** What the other computer says when it does not let this one look. */
export const NOT_ALLOWED = "not allowed there";

/** Files for the other computer, and the folders there to get some from. */
export function Browse(props: { peer: string; name: string; onSend: () => void; onClose: () => void }) {
  const { peer, name, onClose } = props;
  const [shown, setShown] = useState<Folder>();
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(true);
  const [words, setWords] = useState("");
  /** The folder in which something was searched for, while that is shown. */
  const [from, setFrom] = useState<string>();
  /** Counts questions, because only the answer to the latest matters. */
  const latest = useRef(0);

  const open = useCallback(
    async (folder: string, search?: string) => {
      const number = ++latest.current;
      setBusy(true);
      setError(undefined);
      try {
        const found = await (search ? api.filesSearch(peer, folder, search) : api.filesLook(peer, folder));
        if (number !== latest.current) return;
        setShown(found);
        setFrom(search ? folder : undefined);
        if (!search) setWords("");
        setChosen(new Set());
      } catch (reason) {
        if (number !== latest.current) return;
        setError(String(reason));
      }
      setBusy(false);
    },
    [peer],
  );
  useEffect(() => {
    void open("");
    return () => void latest.current++;
  }, [open]);

  function toggle(path: string) {
    const next = new Set(chosen);
    if (!next.delete(path)) next.add(path);
    setChosen(next);
  }
  async function get() {
    setBusy(true);
    setError(undefined);
    try {
      await api.filesGet(peer, [...chosen]);
      onClose();
    } catch (reason) {
      setError(String(reason));
      setBusy(false);
    }
  }

  /** The folder that is open, as a place for files from here. */
  const into = from === undefined ? shown?.folder : undefined;
  async function put(folder: string) {
    setBusy(true);
    setError(undefined);
    try {
      if (await api.filesPut(peer, folder)) return onClose();
    } catch (reason) {
      setError(String(reason));
    }
    setBusy(false);
  }

  const forbidden = error === NOT_ALLOWED;
  const searched = from !== undefined;
  const beginning = !shown?.folder && !searched;
  const inside = (path: string) => path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")));
  return (
    <Modal title={`Files on ${name}`} onClose={onClose}>
      {forbidden ? (
        <p>
          To look at its files, open the details of this computer in NEXUS on {name} and turn on{" "}
          <b>It may use this computer without asking</b>.
        </p>
      ) : (
        <>
          <div className="where">
            <button disabled={beginning || busy} onClick={() => void open(searched ? from : (shown?.parent ?? ""))}>
              Back
            </button>
            <span title={shown?.folder}>
              <bdi>{searched ? `Found in ${from || "all folders"}` : shown?.folder || "Choose a folder"}</bdi>
            </span>
            <form
              role="search"
              onSubmit={(event) => {
                event.preventDefault();
                if (words.trim()) void open((searched ? from : shown?.folder) ?? "", words);
              }}
            >
              <input
                type="search"
                aria-label="Search by name"
                placeholder="Search by name"
                title="In this folder and all inside it"
                maxLength={200}
                value={words}
                onChange={(event) => setWords(event.target.value)}
              />
            </form>
          </div>
          <ul className="entries" aria-busy={busy} aria-label="Folder">
            {shown?.entries.map((entry) => (
              <li key={entry.path}>
                {!beginning && (
                  <input
                    type="checkbox"
                    aria-label={`Choose ${entry.name}`}
                    checked={chosen.has(entry.path)}
                    onChange={() => toggle(entry.path)}
                  />
                )}
                <button title={entry.name} disabled={busy} onClick={() => (entry.folder ? void open(entry.path) : toggle(entry.path))}>
                  <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
                    <path d={entry.folder ? "M3 7V5.5h6L11 8h10v11H3z" : "M6 3h8l4 4v14H6zM14 3v4h4"} />
                  </svg>
                  <span>
                    {entry.name}
                    {searched && <small title={entry.path}>{inside(entry.path)}</small>}
                  </span>
                  {!entry.folder && <small>{size(entry.size)}</small>}
                  {!beginning && <small className="day">{day(entry.changed)}</small>}
                </button>
              </li>
            ))}
            {shown && !shown.entries.length && <li className="none">{searched ? "Nothing has that name" : "Nothing in here"}</li>}
            {!shown && busy && <li className="none">Looking…</li>}
          </ul>
          {shown?.more && (
            <small>{searched ? "There may be more. Search in a smaller folder, or with more words." : "This folder has more, which is not shown."}</small>
          )}
          <ErrorNote>{error}</ErrorNote>
        </>
      )}
      <footer>
        {into && !forbidden ? (
          <button disabled={busy} title={`They arrive in ${into}`} onClick={() => void put(into)}>
            Send files here
          </button>
        ) : (
          <button
            title="They arrive in Downloads"
            onClick={() => {
              onClose();
              props.onSend();
            }}
          >
            Send files there
          </button>
        )}
        <span className="grow" />
        {!forbidden && (
          <button className="primary" disabled={!chosen.size || busy} title="They arrive in Downloads" onClick={() => void get()}>
            {chosen.size ? `Get ${chosen.size}` : "Get"}
          </button>
        )}
      </footer>
    </Modal>
  );
}
