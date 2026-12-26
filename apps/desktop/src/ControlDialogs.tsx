import { useEffect, useRef, useState } from "react";
import { api, type Control, type Permission } from "./api";
import { AllowSteps, ErrorNote, Modal, ScreenSteps } from "./ui";

/** Calls `retry` until macOS allows control, so that nobody has to come back and press again. */
function PermissionBody(props: {
  permission: Permission;
  retry: (prompt: boolean) => Promise<Permission | null>;
  onDone: () => void;
  onCancel: () => void;
  /** One thing was allowed and another is still missing. */
  onMissing?: (permission: Permission) => void;
}) {
  const [error, setError] = useState<string>();
  // The page redraws every second. Depending on these would restart the timer each time.
  const latest = useRef(props);
  latest.current = props;
  useEffect(() => {
    let current = true;
    const timer = setInterval(() => {
      latest.current.retry(false).then(
        (missing) => current && (missing ? latest.current.onMissing?.(missing) : latest.current.onDone()),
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
      const missing = await props.retry(true);
      if (!missing) props.onDone();
      else await (missing.screen ? api.openScreenSettings() : api.openControlSettings());
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <>
      <p className="muted">
        {props.permission.screen
          ? "macOS has to let NEXUS see the screen of this Mac. "
          : "macOS has to let NEXUS use the keyboard and mouse. This gives it full control of this Mac. "}
        Already allowed it? Reopen NEXUS.
      </p>
      {props.permission.screen ? (
        <ScreenSteps />
      ) : (
        <AllowSteps split={props.permission.split} last="Come back here. It goes on by itself." />
      )}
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
export function ControlQuestion(props: { id: number; name: string; screen: boolean; onAnswered: () => void }) {
  const { id, name, screen, onAnswered } = props;
  const [permission, setPermission] = useState<Permission>();
  const [error, setError] = useState<string>();
  /** The answer that a permission is still missing for. */
  const watch = useRef(false);
  const [retry] = useState(() => (prompt: boolean) => api.controlAnswer(id, true, prompt, watch.current));

  const deny = () => void api.controlAnswer(id, false, false).finally(onAnswered);
  async function allow(only: boolean) {
    watch.current = only;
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
        <PermissionBody permission={permission} retry={retry} onDone={onAnswered} onCancel={deny} onMissing={setPermission} />
      </Modal>
    );
  }
  return (
    <Modal title={`Let ${name} ${screen ? "see and control" : "control"} this computer?`} onClose={deny}>
      <p className="muted">
        {screen && "It will see everything on every screen of this computer, can add one, and hears what it plays. "}
        Its keyboard and mouse will work here, as if someone sat at this computer. They can come
        and go until you press Stop in NEXUS, lock the screen or disconnect.
        {screen && " With Only watch, it sees and hears the same but can do nothing here."}
      </p>
      <ErrorNote>{error}</ErrorNote>
      <footer>
        <button onClick={deny}>Don’t allow</button>
        {screen && <button onClick={() => void allow(true)}>Only watch</button>}
        <button className="primary" onClick={() => void allow(false)}>
          Allow
        </button>
      </footer>
    </Modal>
  );
}

/** The computer that sees or uses this one, for as long as it does. */
export function Hosted(props: { control: Control; name: string; refresh: () => Promise<void> }) {
  const { control, refresh } = props;
  const peer = control.hosted!;
  const name = props.name[0].toUpperCase() + props.name.slice(1);
  const [permission, setPermission] = useState<Permission>();
  const [error, setError] = useState<string>();
  const [retry] = useState(() => (prompt: boolean) => api.controlChange(peer, true, prompt));
  async function change(allow: boolean) {
    setError(undefined);
    try {
      const missing = await (allow ? retry(false) : api.controlChange(peer, false, false));
      if (missing) setPermission(missing);
    } catch (reason) {
      setError(String(reason));
    }
    await refresh();
  }
  function done() {
    setPermission(undefined);
    void refresh();
  }
  return (
    <>
      <div className="hosted" role="status">
        <span className="grow">
          <b>{name}</b>{" "}
          {control.only ? "sees this computer and can do nothing here" : control.watched ? "sees and controls this computer" : "is controlling this computer"}
        </span>
        {control.watched && (
          <button onClick={() => void change(Boolean(control.only))}>{control.only ? "Give control" : "Only watch"}</button>
        )}
        <button onClick={() => void api.controlStop().then(refresh)}>Stop</button>
      </div>
      <ErrorNote>{error}</ErrorNote>
      {permission ? (
        <ControlPermission permission={permission} retry={retry} onClose={done} />
      ) : control.wants && (
        <Modal title={`Let ${props.name} control this computer too?`} onClose={() => void change(false)}>
          <p className="muted">
            It sees your screen already. Its keyboard and mouse would then work here too, until you press Only watch or
            Stop in NEXUS.
          </p>
          <footer>
            <button onClick={() => void change(false)}>Keep watching only</button>
            <button className="primary" onClick={() => void change(true)}>
              Allow
            </button>
          </footer>
        </Modal>
      )}
    </>
  );
}
