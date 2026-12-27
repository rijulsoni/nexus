import { useRef } from "react";
import {
  Animated,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  View,
  type GestureResponderEvent,
} from "react-native";
import { tick } from "./feel";
import { Icon, type IconName } from "./icons";
import type { Message } from "./link";
import { color } from "./theme";

const THROW = 40;

function Round(props: { icon: IconName; label: string; disabled?: boolean; onPress: () => void }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.label}
      disabled={props.disabled}
      onPress={props.onPress}
      style={({ pressed }) => [
        styles.round,
        pressed && styles.pressed,
        props.disabled && styles.disabled,
      ]}
    >
      <Icon name={props.icon} />
    </Pressable>
  );
}

/** One row: keyboard, a slider for desktops and windows, and everything else. */
export function Dock(props: {
  ready: boolean;
  send: (message: Message) => void;
  onKeyboard: () => void;
  onMore: () => void;
}) {
  const slide = useRef(new Animated.Value(0)).current;
  const from = useRef<{ x: number; y: number }>(undefined);
  const act = (d: "left" | "right" | "up") => {
    tick(true);
    props.send({ t: "swipe", d });
  };
  const moved = (event: GestureResponderEvent) => {
    if (!from.current) return;
    const x = event.nativeEvent.pageX - from.current.x;
    slide.setValue(Math.max(-THROW, Math.min(THROW, x)));
  };
  const settle = () => {
    from.current = undefined;
    Animated.spring(slide, { toValue: 0, bounciness: 9, useNativeDriver: false }).start();
  };
  const released = (event: GestureResponderEvent) => {
    if (!from.current) return;
    const x = event.nativeEvent.pageX - from.current.x;
    const y = event.nativeEvent.pageY - from.current.y;
    settle();
    // The desktops follow the thumb, as they follow fingers on a real trackpad.
    if (Math.abs(x) > THROW * 0.7 && Math.abs(x) > Math.abs(y)) act(x < 0 ? "left" : "right");
    else act("up");
  };

  return (
    <View style={styles.dock}>
      <Round icon="keyboard" label="Keyboard" disabled={!props.ready} onPress={props.onKeyboard} />
      <View
        style={[styles.slider, !props.ready && styles.disabled]}
        accessible
        accessibilityRole="adjustable"
        accessibilityLabel="Windows and desktops"
        accessibilityHint="Tap to show all windows. Slide sideways to change desktop."
        accessibilityActions={[
          { name: "activate", label: "Show all windows" },
          { name: "increment", label: "Next desktop" },
          { name: "decrement", label: "Previous desktop" },
        ]}
        onAccessibilityAction={({ nativeEvent: { actionName } }) =>
          act(actionName === "increment" ? "left" : actionName === "decrement" ? "right" : "up")
        }
        onStartShouldSetResponder={() => props.ready}
        onResponderGrant={({ nativeEvent }) => {
          from.current = { x: nativeEvent.pageX, y: nativeEvent.pageY };
        }}
        onResponderMove={moved}
        onResponderRelease={released}
        onResponderTerminate={settle}
      >
        <Icon name="left" size={18} tint={color.soft} />
        <Animated.View style={[styles.knob, { transform: [{ translateX: slide }] }]}>
          <Icon name="windows" size={22} tint={color.onMint} />
        </Animated.View>
        <Icon name="right" size={18} tint={color.soft} />
      </View>
      <Round icon="more" label="More" disabled={!props.ready} onPress={props.onMore} />
    </View>
  );
}

export type Choice = "screen" | "files" | "apps" | "air" | "media" | "slides" | "photo" | "file" | "copy" | "fetch";

/** The things used now and then, shown only when asked for. */
export function MoreSheet(props: {
  bottom: number;
  onClose: () => void;
  onPick: (what: Choice) => void;
}) {
  const items = [
    ["screen", "screen", "Computer screen", "see it and touch it"],
    ["files", "files", "Files on the computer", "look and get them here"],
    ["media", "media", "Media control", "play, skip and volume"],
    ["slides", "slides", "Slides", "next, back, timer"],
    ["photo", "photo", "Photo or video", "to computer"],
    ["file", "file", "File", "to computer"],
    ["copy", "toComputer", "Copied text", "to computer"],
    ["fetch", "toPhone", "Copied text", "to this phone"],
    ["air", "air", "Air mouse", "point with the phone"],
    ["apps", "apps", "Apps", "open, lock, restart"],
  ] as const;
  return (
    <View style={styles.cover} accessibilityViewIsModal>
      <Pressable
        style={styles.shade}
        accessibilityRole="button"
        accessibilityLabel="Close menu"
        onPress={props.onClose}
      />
      <View style={[styles.sheet, { paddingBottom: props.bottom + 18 }]}>
        <View style={styles.grip} />
        <View style={styles.tiles}>
          {items.map(([what, icon, title, where]) => (
            <Pressable
              key={what}
              accessibilityRole="button"
              accessibilityLabel={where.startsWith("to ") ? `${title} ${where}` : title}
              onPress={() => props.onPick(what)}
              style={({ pressed }) => [
                styles.tile,
                (what === "screen" || what === "files") && styles.first,
                pressed && styles.pressed,
              ]}
            >
              <Icon name={icon} size={28} tint={color.mint} />
              <View>
                <Text style={styles.title}>{title}</Text>
                <Text style={styles.where}>{where}</Text>
              </View>
            </Pressable>
          ))}
        </View>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  dock: { flexDirection: "row", alignItems: "center", gap: 12 },
  round: {
    width: 58,
    height: 58,
    borderRadius: 29,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.panel,
  },
  slider: {
    flex: 1,
    height: 58,
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    paddingHorizontal: 20,
    borderRadius: 29,
    backgroundColor: color.panel,
    ...(Platform.OS === "web" ? { touchAction: "none", userSelect: "none" } : null),
  } as object,
  knob: {
    width: 76,
    height: 42,
    borderRadius: 21,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.mint,
  },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
  cover: { ...StyleSheet.absoluteFill, justifyContent: "flex-end" },
  shade: { ...StyleSheet.absoluteFill, backgroundColor: "#060b0fb3" },
  sheet: {
    gap: 10,
    paddingTop: 10,
    paddingHorizontal: 16,
    borderTopLeftRadius: 30,
    borderTopRightRadius: 30,
    backgroundColor: color.panel,
  },
  grip: { alignSelf: "center", marginBottom: 6, width: 38, height: 5, borderRadius: 3, backgroundColor: color.line },
  tiles: { flexDirection: "row", flexWrap: "wrap", gap: 10 },
  tile: {
    flexGrow: 1,
    flexBasis: "45%",
    minHeight: 96,
    justifyContent: "space-between",
    gap: 14,
    padding: 16,
    borderRadius: 22,
    backgroundColor: color.raised,
  },
  first: { flexBasis: "100%", minHeight: 0, flexDirection: "row", justifyContent: "flex-start", alignItems: "center" },
  title: { color: color.text, fontSize: 17, fontWeight: "600" },
  where: { color: color.soft, fontSize: 14, lineHeight: 19 },
});
