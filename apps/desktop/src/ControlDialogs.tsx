import { useEffect, useRef, useState } from "react";
import { api, type Permission } from "./api";
import { AllowSteps, ErrorNote, Modal } from "./ui";

/** Calls `retry` until macOS allows control, so that nobody has to come back and press again. */
function PermissionBody(props: {
  permission: Permission;
  retry: (prompt: boolean) => Promise<Permission | null>;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [error, setError] = useState<string>();
  // The page redraws every second. Depending on these would restart the timer each time.
  const latest = useRef(props);
  latest.current = props;
  useEffect(() => {
    let current = true;
    const timer = setInterval(() => {
      latest.current.retry(false).then(
        (missing) => current && !missing && latest.current.onDone(),
        (reason) => current && setError(String(reason)),
      );
    }, 2000);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, []);

  async function open() {
    setError(undefined);
    try {
      // Asking first puts NEXUS in the list that the settings page offers.
      if (await props.retry(true)) await api.openControlSettings();
      else props.onDone();
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <>
      <p className="muted">
        macOS has to let NEXUS use the keyboard and mouse. This gives it full control of this Mac.
        Already allowed it? Reopen NEXUS.
      </p>
      <AllowSteps split={props.permission.split} last="Come back here. It goes on by itself." />
      <ErrorNote>{error}</ErrorNote>
      <footer>
        <button onClick={props.onCancel}>Cancel</button>
        <span className="grow" />
        <button onClick={() => void api.reopen()}>Reopen</button>
        <button className="primary" onClick={() => void open()}>
          Open settings
        </button>
      </footer>
    </>
  );
}

/** Before this computer can use another one. */
export function ControlPermission(props: {
  permission: Permission;
  retry: (prompt: boolean) => Promise<Permission | null>;
  onClose: () => void;
}) {
  return (
    <Modal title="Allow NEXUS first" onClose={props.onClose}>
      <PermissionBody
        permission={props.permission}
        retry={props.retry}
        onDone={props.onClose}
        onCancel={props.onClose}
      />
    </Modal>
  );
}

/** Another computer wants to use this one. Closing it in any way means no. */
export function ControlQuestion(props: { id: number; name: string; onAnswered: () => void }) {
  const { id, name, onAnswered } = props;
  const [permission, setPermission] = useState<Permission>();
  const [error, setError] = useState<string>();
  const [retry] = useState(() => (prompt: boolean) => api.controlAnswer(id, true, prompt));

  const deny = () => void api.controlAnswer(id, false, false).finally(onAnswered);
  async function allow() {
    try {
      const missing = await retry(false);
      if (missing) setPermission(missing);
      else onAnswered();
    } catch (reason) {
      setError(String(reason));
    }
  }

  if (permission) {
    return (
      <Modal title="Allow NEXUS first" onClose={deny}>
        <PermissionBody permission={permission} retry={retry} onDone={onAnswered} onCancel={deny} />
      </Modal>
    );
  }
  return (
    <Modal title={`Let ${name} control this computer?`} onClose={deny}>
      <p className="muted">
        Its keyboard and mouse will work here, as if someone sat at this computer. They can come
        and go until you press Stop in NEXUS, lock the screen or disconnect.
      </p>
      <ErrorNote>{error}</ErrorNote>
      <footer>
        <button onClick={deny}>Don’t allow</button>
        <button className="primary" onClick={() => void allow()}>
          Allow
        </button>
      </footer>
    </Modal>
  );
}
