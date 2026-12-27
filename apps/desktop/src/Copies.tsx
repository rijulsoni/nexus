import { useEffect, useState } from "react";
import { api, type Copy } from "./api";
import { ErrorNote, Modal } from "./ui";

/** The last texts that were copied here. A press copies one again. */
export function CopiesDialog({ blocked, onClose }: { blocked: boolean; onClose: () => void }) {
  const [all, setAll] = useState<Copy[]>();
  const [used, setUsed] = useState(false);
  const [error, setError] = useState<string>();
  const look = () => api.copies().then(setAll, (reason) => setError(String(reason)));
  useEffect(() => {
    void look();
    const timer = setInterval(() => void look(), 1000);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    if (!used) return;
    const timer = setTimeout(() => setUsed(false), 3000);
    return () => clearTimeout(timer);
  }, [used]);

  async function use(id: number) {
    setError(undefined);
    try {
      await api.copiesUse(id);
      setUsed(true);
      await look();
    } catch (reason) {
      setError(String(reason));
    }
  }
  return (
    <Modal title="Copied texts" onClose={onClose}>
      <p className="muted" role="status">
        {used ? "Copied. Paste it where you want." : "Press one to copy it again. They are gone when NEXUS closes."}
      </p>
      {blocked && (
        <div className="line fix">
          <small>macOS won’t let NEXUS see what you copy. In settings, find NEXUS and always allow it.</small>
          <button onClick={() => void api.openPasteSettings().catch((reason) => setError(String(reason)))}>Open settings</button>
        </div>
      )}
      {all?.length === 0 && <p className="muted">Nothing yet. Texts that you copy from now on appear here.</p>}
      <ul className="copies">
        {all?.map((copy) => (
          <li key={copy.id}>
            <button onClick={() => void use(copy.id)}>{copy.text.trim()}{copy.more && "…"}</button>
          </li>
        ))}
      </ul>
      <ErrorNote>{error}</ErrorNote>
      <footer>
        {Boolean(all?.length) && <button onClick={() => void api.copiesClear().then(look)}>Clear</button>}
        <span className="grow" />
        <button className="primary" onClick={onClose}>Done</button>
      </footer>
    </Modal>
  );
}
