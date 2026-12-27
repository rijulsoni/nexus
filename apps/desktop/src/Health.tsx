import { useEffect, useState } from "react";
import { api, type Health } from "./api";

const GB = 1024 ** 3;
const gigabytes = (bytes: number) => (bytes / GB < 10 ? (bytes / GB).toFixed(1) : Math.round(bytes / GB).toLocaleString());

/** What stands out, for whoever wonders why it is slow. */
function verdict({ processor, memory, memory_used, disk, disk_free }: Health): string {
  if (disk && disk_free / disk < 0.03) return "Its disk is almost full, which makes everything there slow.";
  if (processor >= 85) return "It is busy now, so the screen and files may be slow.";
  if (memory && memory_used / memory > 0.92) return "Its memory is almost full, so programs there may be slow.";
  return "It has enough to spare.";
}

/** How busy another computer is, for as long as this is shown. */
export function HealthLine({ peer }: { peer: string }) {
  const [now, setNow] = useState<Health>();
  const [error, setError] = useState<string>();
  useEffect(() => {
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      try {
        const found = await api.health(peer);
        if (!current) return;
        setNow(found);
        setError(undefined);
      } catch (reason) {
        if (!current) return;
        setNow(undefined);
        setError(String(reason).replace(/\.$/, ""));
      }
      timer = setTimeout(() => void look(), 4000);
    };
    // Later, because development mounts everything twice and only the second time counts.
    timer = setTimeout(() => void look());
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [peer]);

  return (
    <div className="health">
      <span className="stack">
        <strong>How busy it is</strong>
        <small role="status">{now ? verdict(now) : error ? `Not known: ${error}.` : "Looking…"}</small>
      </span>
      {now && (
        <dl className="numbers">
          <div>
            <dt>Processor</dt>
            <dd>{now.processor} <small>%</small></dd>
          </div>
          {now.memory > 0 && (
            <div>
              <dt>Memory used</dt>
              <dd>{gigabytes(now.memory_used)} <small>of {gigabytes(now.memory)} GB</small></dd>
            </div>
          )}
          {now.disk > 0 && (
            <div>
              <dt>Free on its disk</dt>
              <dd>{gigabytes(now.disk_free)} <small>of {gigabytes(now.disk)} GB</small></dd>
            </div>
          )}
        </dl>
      )}
    </div>
  );
}
