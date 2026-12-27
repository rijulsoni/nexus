import { useRef } from "react";
import {
  Animated,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
  type GestureResponderEvent,
} from "react-native";
import { tick } from "./feel";
import { Icon, type IconName } from "./icons";
import type { Message } from "./link";
import { Close, color } from "./theme";

const THROW = 40;

function Item(props: { icon: IconName; word: string; label: string; on?: boolean; disabled?: boolean; onPress: () => void }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.label}
      disabled={props.disabled}
      onPress={props.onPress}
      style={({ pressed }) => [
        styles.item,
        props.on && styles.on,
        pressed && styles.pressed,
        props.disabled && styles.disabled,
      ]}
    >
      <Icon name={props.icon} tint={props.on ? color.onAccent : color.text} />
      <Text style={[styles.word, props.on && styles.onWord]} numberOfLines={1}>
        {props.word}
      </Text>
    </Pressable>
  );
}

/** One row: keyboard, a slider for desktops and windows, the screen, and everything else. */
export function Dock(props: {
  ready: boolean;
  watching: boolean;
  send: (message: Message) => void;
  onScreen: () => void;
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
      <Item icon="keyboard" word="Type" label="Type with the keyboard" disabled={!props.ready} onPress={props.onKeyboard} />
      <View
        style={[styles.item, styles.slider, !props.ready && styles.disabled]}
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
        <Animated.View style={[styles.arrows, { transform: [{ translateX: slide }] }]}>
          <Icon name="left" size={14} tint={color.soft} />
          <Icon name="windows" />
          <Icon name="right" size={14} tint={color.soft} />
        </Animated.View>
        <Text style={styles.word} numberOfLines={1}>
          Windows
        </Text>
      </View>
      <Item
        icon="screen"
        word="Screen"
        label={props.watching ? "Leave the screen" : "See the screen"}
        disabled={!props.ready}
        onPress={props.onScreen}
      />
      <Item on icon="apps4" word="More" label="More" disabled={!props.ready} onPress={props.onMore} />
    </View>
  );
}

export type Choice =
  | "screen" | "files" | "apps" | "power" | "air" | "media" | "slides" | "photo" | "file" | "copy" | "fetch";

const SEND = [
  ["photo", "photo", "Photo", "Photo or video to computer"],
  ["file", "file", "File", "File to computer"],
  ["copy", "toComputer", "Copied text", "Copied text to computer"],
] as const;
const REMOTE = [
  ["media", "media", "Media", "Media control"],
  ["slides", "slides", "Slides", "Slides"],
  ["air", "air", "Air mouse", "Air mouse"],
  ["apps", "apps", "Apps", "Apps"],
  ["fetch", "toPhone", "Get its text", "Copied text to this phone"],
  ["power", "power", "Power", "Lock, sleep or restart"],
] as const;

/** Everything else, on a page of its own. */
export function MorePage(props: {
  computer: string;
  insets: { top: number; bottom: number };
  onClose: () => void;
  onPick: (what: Choice) => void;
}) {
  const small = (items: typeof SEND | typeof REMOTE) => (
    <View style={styles.row}>
      {items.map(([what, icon, word, label]) => (
        <Pressable
          key={what}
          accessibilityRole="button"
          accessibilityLabel={label}
          onPress={() => props.onPick(what)}
          style={({ pressed }) => [styles.small, pressed && styles.pressed]}
        >
          <Icon name={icon} />
          <Text style={styles.word} numberOfLines={1}>
            {word}
          </Text>
        </Pressable>
      ))}
    </View>
  );
  const big = (what: "screen" | "files", word: string, about: string, label: string, back: string, tint: string) => (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={() => props.onPick(what)}
      style={({ pressed }) => [styles.big, { backgroundColor: back }, pressed && styles.pressed]}
    >
      <Icon name={what} size={30} tint={tint} />
      <View>
        <Text style={[styles.bigWord, { color: tint }]}>{word}</Text>
        <Text style={[styles.about, { color: tint }]}>{about}</Text>
      </View>
    </Pressable>
  );
  return (
    <View style={[styles.page, { paddingTop: props.insets.top + 10 }]} accessibilityViewIsModal>
      <View style={styles.top}>
        <Text style={styles.title} accessibilityRole="header" numberOfLines={1}>
          {props.computer}
        </Text>
        <Close label="Close menu" onPress={props.onClose} />
      </View>
      <ScrollView contentContainerStyle={{ paddingBottom: props.insets.bottom + 20 }}>
        <View style={styles.row}>
          {big("screen", "Screen", "See it and touch it", "Computer screen", color.blue, color.text)}
          {big("files", "Files", "Look and get them", "Files on the computer", color.yellow, color.onAccent)}
        </View>
        <Text style={styles.heading} accessibilityRole="header">
          Send to the computer
        </Text>
        {small(SEND)}
        <Text style={styles.heading} accessibilityRole="header">
          Remote
        </Text>
        {small(REMOTE)}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  dock: { flexDirection: "row", gap: 8 },
  item: {
    flex: 1,
    minWidth: 0,
    height: 68,
    gap: 5,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: 18,
    backgroundColor: color.raised,
  },
  on: { backgroundColor: color.accent },
  word: { color: color.text, fontSize: 14, fontWeight: "600" },
  onWord: { color: color.onAccent },
  slider: {
    overflow: "hidden",
    ...(Platform.OS === "web" ? { touchAction: "none", userSelect: "none" } : null),
  } as object,
  arrows: { flexDirection: "row", alignItems: "center", gap: 2 },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
  page: { ...StyleSheet.absoluteFill, gap: 14, paddingHorizontal: 12, backgroundColor: color.ground },
  top: { flexDirection: "row", alignItems: "center", gap: 12, paddingLeft: 6 },
  title: { flex: 1, color: color.text, fontSize: 28, fontWeight: "800", letterSpacing: -0.7 },
  row: { flexDirection: "row", flexWrap: "wrap", gap: 10 },
  big: { flexGrow: 1, flexBasis: "45%", minHeight: 148, justifyContent: "space-between", gap: 18, padding: 18, borderRadius: 22 },
  bigWord: { fontSize: 19, fontWeight: "700" },
  about: { fontSize: 14, lineHeight: 19 },
  heading: { marginTop: 24, marginBottom: 10, marginLeft: 6, color: color.text, fontSize: 17, fontWeight: "700" },
  small: {
    flexGrow: 1,
    flexBasis: "30%",
    minHeight: 92,
    gap: 9,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: 18,
    backgroundColor: color.raised,
  },
});
