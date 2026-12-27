import { useCallback, useEffect, useRef, useState } from "react";
import { api, readPins, writePins, type Folder } from "./api";
import { PeekView } from "./Peek";
import { ErrorNote, Icon, type IconName } from "./ui";

function size(bytes: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let at = 0;
  for (; bytes >= 1000 && at < units.length - 1; at++) bytes /= 1000;
  return `${bytes.toFixed(at > 1 && bytes < 100 ? 1 : 0)} ${units[at]}`;
}
const day = (seconds: number) => (seconds ? new Date(seconds * 1000).toLocaleDateString(undefined, { dateStyle: "medium" }) : "");
/** What the other computer says when it does not let this one look. */
export const NOT_ALLOWED = "not allowed there";

/** A colour for each kind of file, so that a long list is easier to look through. */
const TILES: [string, RegExp][] = [
  ["yellow", /\.(jpe?g|png|gif|heic|webp|bmp|svg|tiff?|psd|raw)$/i],
  ["wine", /\.(mp4|mov|mkv|avi|webm|mp3|wav|m4a|flac|aac)$/i],
  ["mint", /\.(xlsx?|csv|numbers|ods)$/i],
  ["orange", /\.(pptx?|key|odp|pdf)$/i],
];
const tile = (name: string) => TILES.find(([, kind]) => kind.test(name))?.[0] ?? "pale";
const Tile = ({ colour, icon }: { colour: string; icon: IconName }) => (
  <span className={`thumb ${colour}`} aria-hidden="true">
    <Icon name={icon} />
  </span>
);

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
  /** How to see the same again. */
  const last = useRef<[string, string?]>([""]);
  const [pins, setPins] = useState(() => readPins(peer));
  /** What the row of buttons is asking for. */
  const [doing, setDoing] = useState<"folder" | "rename" | "trash">();
  const [newName, setNewName] = useState("");
  /** A file whose preview takes the place of the list. */
  const [peeked, setPeeked] = useState<string>();

  const open = useCallback(
    async (folder: string, search?: string) => {
      const number = ++latest.current;
      setBusy(true);
      setError(undefined);
      try {
        const found = await (search ? api.filesSearch(peer, folder, search) : api.filesLook(peer, folder));
        if (number !== latest.current) return;
        setShown(found);
        last.current = [folder, search];
        setDoing(undefined);
        setPeeked(undefined);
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

  useEffect(() => {
    const leave = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.querySelector("dialog[open]")) onClose();
    };
    addEventListener("keydown", leave);
    return () => removeEventListener("keydown", leave);
  }, [onClose]);

  function toggle(path: string) {
    const next = new Set(chosen);
    if (!next.delete(path)) next.add(path);
    setChosen(next);
    setDoing(undefined);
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

  function pin(folder: string) {
    const next = pins.includes(folder) ? pins.filter((other) => other !== folder) : [...pins, folder];
    writePins(peer, next);
    setPins(next);
  }
  /** Changes something over there and shows the result. */
  async function change(work: () => Promise<void>) {
    setBusy(true);
    setError(undefined);
    let failed: string | undefined;
    try {
      await work();
    } catch (reason) {
      failed = String(reason);
    }
    // Also after a failure, because a part may be done.
    await open(...last.current);
    if (failed) setError(failed);
  }

  const forbidden = error === NOT_ALLOWED;
  const searched = from !== undefined;
  const beginning = !shown?.folder && !searched;
  const paths = [...chosen];
  const only = paths.length === 1 ? shown?.entries.find((entry) => entry.path === paths[0]) : undefined;
  const bin = shown?.entries.some((entry) => entry.path.includes("\\")) ? "Recycle Bin" : "Trash";
  const named = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
  const inside = (path: string) => path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")));
  return (
    <section className="browse" aria-label={`Files on ${name}`}>
      <header className="page-head">
        <button
          className="square"
          aria-label="Back"
          disabled={busy && !beginning && !peeked}
          onClick={() => (peeked ? setPeeked(undefined) : beginning || forbidden ? onClose() : void open(searched ? from : (shown?.parent ?? "")))}
        >
          <Icon name="back" />
        </button>
        <div className="grow">
          <h1 title={peeked ?? shown?.folder}>
            {peeked ? named(peeked) : searched ? "Found" : shown?.folder ? named(shown.folder) : "Files"}
          </h1>
          <p className="muted path">
            On {name}
            {(peeked || searched || shown?.folder) && (
              <>
                {", "}
                <bdi>{peeked ? inside(peeked) : searched ? `in ${from || "all folders"}` : shown?.folder}</bdi>
              </>
            )}
          </p>
        </div>
        {!forbidden && (
          <>
            {into && !peeked && (
              <button className="pin" title="Pinned folders are at the beginning" aria-pressed={pins.includes(into)} onClick={() => pin(into)}>
                <Icon name="star" />
                {pins.includes(into) ? "Unpin" : "Pin"}
              </button>
            )}
            <form
              role="search"
              onSubmit={(event) => {
                event.preventDefault();
                if (words.trim()) void open((searched ? from : shown?.folder) ?? "", words);
              }}
            >
              <Icon name="search" />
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
          </>
        )}
        <button className="square" aria-label="Close" title={`Back to ${name}`} onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      {forbidden ? (
        <p className="grow">
          To look at its files, open NEXUS on {name}, choose this computer there and turn on{" "}
          <b>It may use this computer without asking</b>.
        </p>
      ) : (
        <>
          {!beginning && !peeked && (
            <form
              className="filetools"
              aria-label="Change files"
              onSubmit={(event) => {
                event.preventDefault();
                if (doing === "folder" && into) void change(() => api.filesFolder(peer, into, newName));
                if (doing === "rename" && only) void change(() => api.filesRename(peer, only.path, newName));
                if (doing === "trash") void change(() => api.filesTrash(peer, paths));
              }}
            >
              {doing === "trash" ? (
                <span>Move {only ? `“${only.name}”` : `${paths.length} things`} to the {bin} on {name}?</span>
              ) : doing ? (
                <input
                  autoFocus
                  aria-label="New name"
                  placeholder={doing === "folder" ? "Name of the new folder" : undefined}
                  maxLength={200}
                  spellCheck={false}
                  value={newName}
                  onChange={(event) => setNewName(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key !== "Escape") return;
                    // Otherwise it closes the window too.
                    event.preventDefault();
                    setDoing(undefined);
                  }}
                />
              ) : (
                <>
                  {into && (
                    <button type="button" disabled={busy} onClick={() => (setNewName(""), setDoing("folder"))}>New folder</button>
                  )}
                  {only && !only.folder && (
                    <button type="button" disabled={busy} title="Without getting the whole file" onClick={() => setPeeked(only.path)}>Preview</button>
                  )}
                  {only && (
                    <button type="button" disabled={busy} onClick={() => (setNewName(only.name), setDoing("rename"))}>Rename</button>
                  )}
                  {chosen.size > 0 && (
                    <button type="button" disabled={busy} onClick={() => setDoing("trash")}>Move to {bin}</button>
                  )}
                </>
              )}
              {doing && (
                <>
                  <button type="button" onClick={() => setDoing(undefined)}>Cancel</button>
                  <button className="primary" disabled={busy || (doing !== "trash" && !newName.trim())}>
                    {doing === "folder" ? "Make" : doing === "rename" ? "Rename" : "Move"}
                  </button>
                </>
              )}
            </form>
          )}
          {peeked && <PeekView key={peeked} peer={peer} path={peeked} />}
          {!peeked && <ul className="entries" aria-busy={busy} aria-label="Folder">
            {beginning && shown && pins.map((folder) => (
              <li key={`pin ${folder}`}>
                <button title={folder} disabled={busy} onClick={() => void open(folder)}>
                  <Tile colour="yellow" icon="star" />
                  <span>
                    {named(folder)}
                    <small>{folder}</small>
                  </span>
                </button>
                <button className="round" title="Unpin" aria-label={`Unpin ${named(folder)}`} onClick={() => pin(folder)}>
                  <Icon name="close" />
                </button>
              </li>
            ))}
            {shown?.entries.map((entry) => (
              <li key={entry.path} className={chosen.has(entry.path) ? "chosen" : undefined}>
                {!beginning && (
                  <input
                    type="checkbox"
                    aria-label={`Choose ${entry.name}`}
                    checked={chosen.has(entry.path)}
                    onChange={() => toggle(entry.path)}
                  />
                )}
                <button title={entry.name} disabled={busy} onClick={() => (entry.folder ? void open(entry.path) : toggle(entry.path))}>
                  <Tile colour={entry.folder ? "blue" : tile(entry.name)} icon={entry.folder ? "folder" : "file"} />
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
          </ul>}
          {shown?.more && (
            <small>{searched ? "There may be more. Search in a smaller folder, or with more words." : "This folder has more, which is not shown."}</small>
          )}
          <ErrorNote>{error}</ErrorNote>
        </>
      )}
      <footer className="tray">
        <strong className="grow" aria-live="polite">
          {forbidden ? "" : chosen.size ? `${chosen.size} chosen` : beginning ? "" : "Choose what you want"}
        </strong>
        {into && !forbidden ? (
          <button disabled={busy} title={`They arrive in ${into}`} onClick={() => void put(into)}>
            <Icon name="up" /> Send files here
          </button>
        ) : (
          <button
            title="They arrive in Downloads"
            onClick={() => {
              onClose();
              props.onSend();
            }}
          >
            <Icon name="up" /> Send files there
          </button>
        )}
        {!forbidden && (
          <button className="primary" disabled={!chosen.size || busy} title="They arrive in Downloads" onClick={() => void get()}>
            Get them
          </button>
        )}
      </footer>
    </section>
  );
}
