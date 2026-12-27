import { useCallback, useEffect, useState } from "react";
import { api, type Permission } from "./api";
import { ControlPermission } from "./ControlDialogs";
import { ErrorNote, Switch } from "./ui";

/** Whether another computer may use this one when nobody is here to press Allow. */
export function Unattended({ peer, name }: { peer: string; name: string }) {
  const [on, setOn] = useState<boolean>();
  const [asking, setAsking] = useState(false);
  const [permission, setPermission] = useState<Permission>();
  const [error, setError] = useState<string>();

  const look = useCallback(async () => {
    setOn((await api.unattended()).includes(peer));
  }, [peer]);
  useEffect(() => {
    look().catch((reason) => setError(String(reason)));
  }, [look]);

  const turnOn = useCallback(
    async (prompt: boolean) => {
      const missing = await api.unattendedSet(peer, true, prompt);
      await look();
      return missing;
    },
    [peer, look],
  );
  async function set(next: boolean) {
    setError(undefined);
    setAsking(false);
    try {
      if (next) setPermission((await turnOn(false)) ?? undefined);
      else await api.unattendedSet(peer, false, false);
      await look();
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <>
      <Switch
        label="It may use this computer without asking"
        hint="For when nobody is here to press Allow"
        on={Boolean(on) || asking}
        disabled={on === undefined}
        onChange={(next) => (next ? setAsking(true) : void set(false))}
      />
      {asking && (
        <div className="line fix" role="alert">
          <small>
            {name} can then see, control and restart this one and get its files at any time. This computer stays awake
            and unlocked, so anyone near it can use it too.
          </small>
          <button onClick={() => setAsking(false)}>Cancel</button>
          <button className="primary" onClick={() => void set(true)}>
            Turn on
          </button>
        </div>
      )}
      <ErrorNote>{error}</ErrorNote>
      {permission && (
        <ControlPermission permission={permission} retry={turnOn} onClose={() => setPermission(undefined)} />
      )}
    </>
  );
}
