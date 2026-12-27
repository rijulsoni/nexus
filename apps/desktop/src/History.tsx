import { useEffect, useState } from "react";
import { api, type Label, type Past } from "./api";
import { ErrorNote, Icon, Thumb } from "./ui";

const DAY = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
const TIME = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

function dayOf(at: number): string {
  const day = new Date(at * 1000);
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  if (day.toDateString() === new Date().toDateString()) return "Today";
  return day.toDateString() === yesterday.toDateString() ? "Yesterday" : DAY.format(day);
}

function files({ names = [], count = 0 }: Past): string {
  const more = count - names.length;
  return names.join(", ") + (more > 0 ? ` and ${more} more` : "");
}

/** It has the pointer and the keyboard as long as it is connected. */
const isPhone = (past: Past) => past.peer.startsWith("phone:");

function told(past: Past): string {
  switch (past.kind) {
    case "connected":
      return isPhone(past) ? "Connected, and can control this computer" : "Connected";
    case "disconnected":
      return "Disconnected";
    case "watching":
      return isPhone(past) ? "Started to see the screen" : "Started to see and control this computer";
    case "seeing":
      return "Started to see the screen, and nothing more";
    case "controlling":
      return "Started to control this computer";
    case "ended":
      return "Stopped controlling this computer";
    case "unwatched":
      return "Stopped seeing the screen";
    case "looked":
      return "Looked through folders here";
    case "took":
      return `Asked for files from here: ${files(past)}`;
    case "sent":
      return `Got files that were sent from here: ${files(past)}`;
    case "got":
      return `Sent files to this computer: ${files(past)}`;
    case "locked":
      return "Locked this computer";
    case "slept":
      return "Put this computer to sleep";
    case "restarted":
      return "Restarted this computer";
    case "made":
      return `Made a new folder here: ${files(past)}`;
    case "renamed":
      return `Gave a file or folder here another name: ${files(past)}`;
    case "trashed":
      return `Threw files away here: ${files(past)}`;
    case "closed":
      return `Closed a program here: ${files(past)}`;
    case "hid":
      return "Hid the screen of this computer";
  }
}

/** What other computers and phones did with this one. */
export function HistoryPage({ labels }: { labels: Record<string, Label> }) {
  const [all, setAll] = useState<Past[]>();
  const [sure, setSure] = useState(false);
  const [error, setError] = useState<string>();

  useEffect(() => {
    const look = () => void api.history().then(setAll, (reason) => setError(`Couldn’t read the history: ${reason}`));
    look();
    const timer = setInterval(look, 3000);
    return () => clearInterval(timer);
  }, []);

  async function clear() {
    if (!sure) return setSure(true);
    setSure(false);
    try {
      await api.historyClear();
      setAll([]);
      setError(undefined);
    } catch (reason) {
      setError(`Couldn’t clear the history: ${reason}`);
    }
  }

  const days: [string, Past[]][] = [];
  for (const past of all ?? []) {
    const day = dayOf(past.at);
    if (days.at(-1)?.[0] !== day) days.push([day, []]);
    days.at(-1)![1].push(past);
  }

  return (
    <>
      <header className="page-head">
        <h1>History</h1>
        {days.length > 0 && (
          <button onClick={() => void clear()} onBlur={() => setSure(false)}>
            {sure ? "Clear everything?" : "Clear"}
          </button>
        )}
      </header>
      <ErrorNote>{error}</ErrorNote>
      {all && days.length === 0 && (
        <section className="card">
          <p className="muted pad">Nothing yet. When another computer or a phone connects, uses this one or moves files, it shows here.</p>
        </section>
      )}
      {days.map(([day, list]) => (
        <section className="card" key={day}>
          <h2>{day}</h2>
          {list.map((past, index) => (
            // Entries have no number of their own, and new ones come first.
            <div className="line past" key={list.length - index}>
              {isPhone(past) ? <span className="small-phone"><Icon name="phone" /></span> : <Thumb fingerprint={past.peer} />}
              <span className="stack grow">
                <strong>{labels[past.peer]?.name || past.name || "Unnamed computer"}</strong>
                <small>{told(past)}</small>
              </span>
              <small>{TIME.format(past.at * 1000)}</small>
            </div>
          ))}
        </section>
      ))}
      {days.length > 0 && <p className="muted note">Kept only on this computer. Typed and copied things are never in it.</p>}
    </>
  );
}
