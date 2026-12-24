import * as ScreenOrientation from "expo-screen-orientation";
import { StatusBar } from "expo-status-bar";
import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from "react";
import { Pressable, StyleSheet, View } from "react-native";
import { tick } from "./feel";
import { Icon, type IconName } from "./icons";
import type { Message } from "./link";
import { color } from "./theme";
import { Viewer, type ViewerHandle } from "./Viewer";

export type ScreenHandle = {
  /** Pictures begin, sealed with this key. */
  begin: (key: string) => void;
  picture: (sealed: string) => void;
};

const { LANDSCAPE, PORTRAIT_UP } = ScreenOrientation.OrientationLock;
/** The phone may refuse, and then the picture is only as large as it was. */
export const turn = (wide: boolean) =>
  void ScreenOrientation.lockAsync(wide ? LANDSCAPE : PORTRAIT_UP).catch(() => {});

/** Kept until the app is closed. */
let lastFill = false;

function Round(props: { icon: IconName; label: string; onPress: () => void }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.label}
      onPress={props.onPress}
      style={({ pressed }) => [styles.round, pressed && styles.pressed]}
    >
      <Icon name={props.icon} size={22} />
    </Pressable>
  );
}

/** The computer's screen, to look at and to touch. */
export function Screen(props: {
  ref?: Ref<ScreenHandle>;
  ready: boolean;
  /** Fills the phone, turned sideways. */
  wide: boolean;
  send: (message: Message) => boolean;
  onWide: (wide: boolean) => void;
  onKeyboard: () => void;
  onClose: (reason?: string) => void;
  children?: ReactNode;
}) {
  const { ready, wide, send } = props;
  const [fill, setFill] = useState(lastFill);
  const viewer = useRef<ViewerHandle>(null);
  /** Upright, a stretched picture would be unreadable. */
  const shape = () => viewer.current?.post(JSON.stringify({ fill: wide && fill }));
  const room = useRef<{ w: number; h: number }>(undefined);
  /** For what outlives one drawing of this. */
  const now = useRef(props);
  now.current = props;
  const ask = () => {
    if (now.current.ready && room.current) now.current.send({ t: "screen", ...room.current });
  };

  useImperativeHandle(
    props.ref,
    () => ({
      begin: (key) => viewer.current?.post(JSON.stringify({ key })),
      picture: (sealed) => viewer.current?.post(sealed),
    }),
    [],
  );
  // Again after each lost connection.
  useEffect(() => {
    if (ready) ask();
    else viewer.current?.post(JSON.stringify({ off: true }));
  }, [ready]);
  useEffect(() => {
    turn(wide);
  }, [wide]);
  useEffect(shape, [wide, fill]);
  useEffect(
    () => () => {
      now.current.send({ t: "screenoff" });
      turn(false);
    },
    [],
  );

  function said(text: string) {
    const message = JSON.parse(text);
    if (message.t === "felt") return tick(!!message.strong);
    if (message.t === "trouble") {
      return props.onClose(
        message.s === "old"
          ? "This phone can’t show it yet. Update Android System WebView, or iOS."
          : `The screen can’t be shown: ${message.s}`,
      );
    }
    if (message.t === "ready" || message.t === "room") {
      room.current = { w: message.w, h: message.h };
      if (message.t === "ready") {
        shape();
        return ask();
      }
    }
    send(message);
  }

  return (
    <View style={[styles.frame, wide && styles.whole]}>
      {wide && <StatusBar hidden />}
      <Viewer ref={viewer} onSaid={said} />
      <View style={[styles.buttons, wide && styles.beside]} pointerEvents="box-none">
        {wide && <Round icon="keyboard" label="Keyboard" onPress={props.onKeyboard} />}
        {wide && (
          <Round
            icon={fill ? "fit" : "fill"}
            label={fill ? "True shape" : "Fill the phone"}
            onPress={() => {
              lastFill = !fill;
              setFill(lastFill);
            }}
          />
        )}
        <Round
          icon={wide ? "smaller" : "larger"}
          label={wide ? "Upright" : "Full screen"}
          onPress={() => props.onWide(!wide)}
        />
        {wide && <Round icon="close" label="Close the screen" onPress={() => props.onClose()} />}
      </View>
      {props.children}
    </View>
  );
}

const styles = StyleSheet.create({
  frame: { flex: 1, minHeight: 120, overflow: "hidden", borderRadius: 24, backgroundColor: "#0a1015" },
  whole: { borderRadius: 0 },
  buttons: { position: "absolute", right: 12, bottom: 12, flexDirection: "row", gap: 10 },
  beside: { top: 0, bottom: 0, flexDirection: "column", justifyContent: "center" },
  round: {
    width: 46,
    height: 46,
    borderRadius: 23,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: "#263541cc",
    borderWidth: 1,
    borderColor: color.line,
  },
  pressed: { opacity: 0.6 },
});
