import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { PAGE } from "./page";

export type ViewerHandle = { post: (text: string) => void };

/** The same page in a browser, for trying it without a phone. */
export function Viewer(props: { ref?: Ref<ViewerHandle>; onSaid: (text: string) => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const said = useRef(props.onSaid);
  said.current = props.onSaid;
  useImperativeHandle(
    props.ref,
    () => ({ post: (text) => frame.current?.contentWindow?.postMessage(text, "*") }),
    [],
  );
  useEffect(() => {
    const hear = (event: MessageEvent) =>
      event.source === frame.current?.contentWindow && said.current(event.data);
    addEventListener("message", hear);
    return () => removeEventListener("message", hear);
  }, []);
  return <iframe ref={frame} srcDoc={PAGE} title="Computer screen" allow="autoplay" style={{ flex: 1, border: 0 }} />;
}
