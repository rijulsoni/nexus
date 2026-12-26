import { useEffect, useRef, useState } from "react";
import { api, type Message } from "./api";
import { ErrorNote, Modal } from "./ui";

/** Pages that a message names, each with the part of its address that says whose it is. */
function links(text: string): { link: string; host: string }[] {
  const found = new Map<string, string>();
  for (const word of text.split(/\s+/)) {
    const link = /^https?:\/\/[\x21-\x7e]+$/.test(word) ? word.replace(/[.,;:!?)\]'"]+$/, "") : "";
    if (link && URL.canParse(link)) found.set(link, new URL(link).host);
  }
  return [...found].slice(0, 3).map(([link, host]) => ({ link, host }));
}
const time = (seconds: number) => new Date(seconds * 1000).toLocaleTimeString(undefined, { timeStyle: "short" });

function Links({ text }: { text: string }) {
  const [error, setError] = useState<string>();
  return (
    <>
      {links(text).map(({ link, host }) => (
        <button key={link} title={link} onClick={() => void api.talkOpen(link).catch((reason) => setError(String(reason)))}>
          Open {host}
        </button>
      ))}
      {error && <small className="bad">{error}</small>}
    </>
  );
}

/** The last message from elsewhere, until someone here has seen it. */
export function TalkBar(props: { news?: Message | null; seen: number; nameOf: (peer: string) => string; onReply: (peer: string) => void; onClose: () => void }) {
  const { news, nameOf } = props;
  if (!news || news.id <= props.seen) return null;
  return (
    <section className="card files" aria-label="Message">
      <div className="line">
        <span className="grow brief" role="status">
          <b>{nameOf(news.peer)}</b>: {news.text}
        </span>
        <Links text={news.text} />
        <button className="primary" onClick={() => props.onReply(news.peer)}>Reply</button>
        <button onClick={props.onClose}>Close</button>
      </div>
    </section>
  );
}

/** Messages with whoever sits at the other computer. A link among them opens only when pressed. */
export function TalkDialog(props: { peer: string; name: string; connected: boolean; onClose: () => void }) {
  const { peer, name, connected } = props;
  const [all, setAll] = useState<Message[]>([]);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const list = useRef<HTMLUListElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const last = all.at(-1)?.id;
  // The dialog itself would choose its first button.
  useEffect(() => input.current?.focus(), []);

  useEffect(() => {
    let open = true;
    const look = () => void api.talkAll(peer).then((next) => open && setAll(next), () => {});
    look();
    const timer = setInterval(look, 1000);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [peer]);
  useEffect(() => {
    list.current?.scrollTo({ top: list.current.scrollHeight });
  }, [last]);

  async function send() {
    if (!text.trim() || busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await api.talkSend(peer, text);
      setText("");
      setAll(await api.talkAll(peer));
    } catch (reason) {
      setError(`Not sent: ${reason}`);
    }
    setBusy(false);
  }

  return (
    <Modal title={`Messages with ${name}`} onClose={props.onClose}>
      <ul className="talk" ref={list} aria-label="Messages" aria-live="polite">
        {all.map((message) => (
          <li key={message.id} className={message.mine ? "mine" : undefined}>
            <p>{message.text}</p>
            {!message.mine && <Links text={message.text} />}
            <small>{time(message.at)}</small>
          </li>
        ))}
        {!all.length && <li className="none">Write something, or paste a link to open there. Messages are gone once NEXUS is closed.</li>}
      </ul>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        <label className="field">
          <textarea
            aria-label="Message"
            rows={2}
            maxLength={4000}
            ref={input}
            value={text}
            placeholder={connected ? "Message or link" : "Not connected"}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
              event.preventDefault();
              void send();
            }}
          />
        </label>
        <ErrorNote>{error}</ErrorNote>
        <footer>
          <button className="primary" disabled={!connected || busy || !text.trim()}>Send</button>
        </footer>
      </form>
    </Modal>
  );
}
