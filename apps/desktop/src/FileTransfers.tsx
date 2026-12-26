import { useState } from "react";
import { api, type Files, type Moving } from "./api";
import { ErrorNote, Modal } from "./ui";

function size(bytes: number) {
  const units = ["bytes", "KB", "MB", "GB"];
  let unit = 0;
  while (bytes >= 1024 && unit < 3) {
    bytes /= 1024;
    unit++;
  }
  return `${unit && bytes < 10 ? bytes.toFixed(1) : Math.round(bytes)} ${units[unit]}`;
}
export const count = (files: number) => (files === 1 ? "1 file" : `${files} files`);

/** Another computer wants to send files. Closing it in any way means no. */
export function FilesQuestion(props: { asked: NonNullable<Files["asked"]>; name: string; onAnswered: () => void }) {
  const { asked, name, onAnswered } = props;
  const [error, setError] = useState<string>();
  const deny = () => void api.filesAnswer(asked.id, false).finally(onAnswered);
  return (
    <Modal title={`Take ${count(asked.count)} from ${name}?`} onClose={deny}>
      <ul className="offered">
        {asked.names.map((file, index) => (
          <li key={index}>{file}</li>
        ))}
        {asked.more > 0 && <li>and {asked.more} more</li>}
      </ul>
      <p className="muted">{size(asked.size)} in all. They go to your Downloads folder.</p>
      <ErrorNote>{error}</ErrorNote>
      <footer>
        <button onClick={deny}>Decline</button>
        <button
          className="primary"
          onClick={() =>
            void api.filesAnswer(asked.id, true).then(onAnswered, (reason) => setError(String(reason)))
          }
        >
          Accept
        </button>
      </footer>
    </Modal>
  );
}

/** What is on its way, and how the last files ended. Nothing at all when there is nothing. */
export function FilesBar(props: { files?: Files; nameOf: (peer: string) => string; refresh: () => Promise<void> }) {
  const { files, nameOf, refresh } = props;
  const [seen, setSeen] = useState<string>();
  if (!files) return null;
  const { ended } = files;
  const bar = (moving: Moving, incoming: boolean) => (
    <div className="line" key={String(incoming)}>
      <span className="going">
        {moving.name === null ? (
          `Waiting for ${nameOf(moving.peer)} to accept`
        ) : (
          <>
            {moving.paused ? "Paused:" : incoming ? "Getting" : "Sending"} <b>{moving.name}</b>
            {moving.waiting > 0 && `, ${moving.waiting} more to go`}
            {moving.paused && `. Goes on once ${nameOf(moving.peer)} is connected again`}
            <progress max={100} value={moving.percent} aria-label={incoming ? "Arrived so far" : "Sent so far"} />
          </>
        )}
      </span>
      <button onClick={() => void api.filesStop(incoming).then(refresh)}>Stop</button>
    </div>
  );
  // The offer itself is a question of its own.
  const incoming = files.incoming?.name ? files.incoming : null;
  const moving = Boolean(incoming || files.outgoing);
  const result = ended && !moving ? JSON.stringify(ended) : undefined;
  if (!moving && (!result || result === seen)) return null;
  return (
    <section className="card files" aria-label="Files">
      {files.outgoing && bar(files.outgoing, false)}
      {incoming && bar(incoming, true)}
      {ended && !moving && (
        <div className="line">
          <span role="status">
            {ended.error
              ? `${ended.incoming ? "Files from" : "Files to"} ${nameOf(ended.peer)}: ${ended.error}.`
              : ended.incoming
                ? ended.copied
                  ? `Paste ${count(ended.count)} from ${nameOf(ended.peer)} where you want ${ended.count === 1 ? "it" : "them"}.`
                  : `${count(ended.count)} from ${nameOf(ended.peer)} saved in ${ended.folder ?? "Downloads"}.`
                : `${nameOf(ended.peer)} has ${count(ended.count)}.`}
          </span>
          {ended.incoming && !ended.copied && !ended.error && <button onClick={() => void api.filesShow()}>Show</button>}
          <button onClick={() => setSeen(result)}>Close</button>
        </div>
      )}
    </section>
  );
}
