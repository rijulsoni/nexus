import { useRef } from "react";
import {
  Platform,
  Pressable,
  StyleSheet,
  Text,
  View,
  type GestureResponderEvent,
} from "react-native";
import { tick } from "./feel";
import { Icon, type IconName } from "./icons";
import type { MediaKey, Message } from "./link";
import { color } from "./theme";

/** How far the thumb travels for one step of volume. */
const STEP = 16;

/** Playback and volume, for watching from across the room. */
export function Media(props: {
  ready: boolean;
  send: (message: Message) => void;
  onClose: () => void;
  /** Skipping reaches only the window in front, which is worth saying. */
  onSkip: () => void;
}) {
  const at = useRef<number>(undefined);
  const width = useRef(1);
  const press = (message: Message) => {
    tick();
    props.send(message);
  };
  const media = (k: MediaKey) => press({ t: "media", k });
  const slid = useRef(false);

  const moved = ({ nativeEvent }: GestureResponderEvent) => {
    if (at.current === undefined) return;
    const steps = Math.trunc((nativeEvent.pageX - at.current) / STEP);
    if (!steps) return;
    slid.current = true;
    at.current += steps * STEP;
    for (let i = 0; i < Math.abs(steps); i++) media(steps > 0 ? "louder" : "quieter");
  };

  const skip = (k: "left" | "right") => {
    press({ t: "key", k });
    props.onSkip();
  };

  const named = (icon: IconName, word: string, label: string, onPress: () => void) => (
    <View style={styles.named}>
      {button(icon, label, onPress)}
      <Text style={styles.caption} numberOfLines={1} importantForAccessibility="no" aria-hidden>
        {word}
      </Text>
    </View>
  );
  const button = (icon: IconName, label: string, onPress: () => void, big = false) => (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      disabled={!props.ready}
      onPress={onPress}
      style={({ pressed }) => [
        styles.button,
        big && styles.big,
        pressed && styles.pressed,
        !props.ready && styles.disabled,
      ]}
    >
      <Icon name={icon} size={big ? 32 : 26} tint={big ? color.onMint : color.text} />
    </Pressable>
  );

  return (
    <View style={styles.panel}>
      <View style={styles.top}>
        <Text style={styles.title}>Media</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close media"
          hitSlop={8}
          onPress={props.onClose}
          style={({ pressed }) => [styles.close, pressed && styles.pressed]}
        >
          <Icon name="close" size={20} tint={color.soft} />
        </Pressable>
      </View>
      <View style={styles.row}>
        {named("previous", "Previous", "Previous", () => media("previous"))}
        {/* Video players skip a few seconds with the arrow keys. */}
        {named("back", "Rewind", "Skip back", () => skip("left"))}
        {button("play", "Play or pause", () => media("play"), true)}
        {named("forward", "Forward", "Skip forward", () => skip("right"))}
        {named("next", "Next", "Next", () => media("next"))}
      </View>
      <View style={styles.row}>
        {button("mute", "Mute", () => media("mute"))}
        <View
          style={[styles.volume, !props.ready && styles.disabled]}
          onLayout={({ nativeEvent }) => {
            width.current = nativeEvent.layout.width;
          }}
          accessible
          accessibilityRole="adjustable"
          accessibilityLabel="Volume"
          accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
          onAccessibilityAction={({ nativeEvent }) =>
            media(nativeEvent.actionName === "increment" ? "louder" : "quieter")
          }
          onStartShouldSetResponder={() => props.ready}
          onResponderGrant={({ nativeEvent }) => {
            at.current = nativeEvent.pageX;
            slid.current = false;
          }}
          onResponderMove={moved}
          onResponderRelease={({ nativeEvent }) => {
            at.current = undefined;
            // A tap is one step towards the side that was tapped.
            if (!slid.current)
              media(nativeEvent.locationX > width.current / 2 ? "louder" : "quieter");
          }}
          onResponderTerminate={() => {
            at.current = undefined;
          }}
        >
          <Text style={styles.sign} pointerEvents="none">
            −
          </Text>
          <Text style={styles.word} pointerEvents="none">
            Slide for volume
          </Text>
          <Text style={styles.sign} pointerEvents="none">
            +
          </Text>
        </View>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  panel: { gap: 14, padding: 16, borderRadius: 30, backgroundColor: color.panel },
  top: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
  title: { paddingLeft: 4, color: color.text, fontSize: 16, fontWeight: "600" },
  close: { width: 36, height: 36, alignItems: "center", justifyContent: "center" },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 10 },
  button: {
    width: 52,
    height: 52,
    borderRadius: 26,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.raised,
  },
  named: { alignItems: "center", gap: 6 },
  caption: { color: color.soft, fontSize: 12 },
  big: { width: 72, height: 72, borderRadius: 36, backgroundColor: color.mint },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
  volume: {
    flex: 1,
    height: 52,
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    paddingHorizontal: 20,
    borderRadius: 26,
    backgroundColor: color.raised,
    ...(Platform.OS === "web" ? { touchAction: "none", userSelect: "none" } : null),
  } as object,
  sign: { color: color.text, fontSize: 24, fontWeight: "600" },
  word: { color: color.soft, fontSize: 15 },
});
