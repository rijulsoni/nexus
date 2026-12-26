import { useEffect, useRef, useState } from "react";
import { api, type Peek } from "./api";

/** What a file on the other computer looks like, before all of it is fetched. */
export function PeekView({ peer, path }: { peer: string; path: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [peek, setPeek] = useState<Peek>();
  const [error, setError] = useState<string>();
  useEffect(() => {
    let current = true;
    api.filesPeek(peer, path).then(
      (found) => current && setPeek(found),
      (reason) => current && setError(String(reason)),
    );
    return () => void (current = false);
  }, [peer, path]);
  useEffect(() => {
    if (!peek?.width || !canvas.current) return;
    canvas.current.width = peek.width;
    canvas.current.height = peek.height;
    canvas.current.getContext("2d")!.putImageData(new ImageData(peek.pixels, peek.width, peek.height), 0, 0);
  }, [peek]);

  const nothing = peek && !peek.width && !peek.text;
  return (
    <div className="peek" role="region" aria-label="Preview">
      {peek?.text && <pre tabIndex={0}>{peek.text}</pre>}
      {Boolean(peek?.width) && <canvas ref={canvas} role="img" aria-label="Preview of the file" />}
      {!peek && !error && <p className="muted">Looking…</p>}
      {nothing && <p className="muted">There is no preview of this file.</p>}
      {error && <p className="bad">{error}</p>}
    </div>
  );
}
