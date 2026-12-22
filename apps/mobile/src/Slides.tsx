import { useEffect, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { tick } from "./feel";
import { Icon } from "./icons";
import type { Message } from "./link";
import { color } from "./theme";

function clock(seconds: number): string {
  const two = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(seconds / 3600);
  const rest = `${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}`;
  return hours ? `${hours}:${rest}` : rest;
}

/** Slides and a timer. The buttons are large enough to find without looking. */
export function Slides(props: {
  ready: boolean;
  send: (message: Message) => void;
  onClose: () => void;
}) {
  const [start, setStart] = useState(() => Date.now());
  const [now, setNow] = useState(start);
  // Counted from the start time, so it stays right after the phone was locked.
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, []);
  const restart = () => {
    tick();
    const from = Date.now();
    setStart(from);
    setNow(from);
  };
  const go = (k: "left" | "right") => {
    tick(true);
    props.send({ t: "key", k });
  };
  const time = clock(Math.max(0, Math.floor((now - start) / 1000)));

  return (
    <View style={styles.panel}>
      <View style={styles.top}>
        <Text style={styles.title}>Slides</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Timer ${time}. Restart`}
          hitSlop={8}
          onPress={restart}
          style={({ pressed }) => [styles.timer, pressed && styles.pressed]}
        >
          <Text style={styles.time}>{time}</Text>
          <Icon name="restart" size={18} tint={color.soft} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close slides"
          hitSlop={8}
          onPress={props.onClose}
          style={({ pressed }) => [styles.close, pressed && styles.pressed]}
        >
          <Icon name="close" size={20} tint={color.soft} />
        </Pressable>
      </View>
      <View style={styles.row}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Previous slide"
          disabled={!props.ready}
          onPress={() => go("left")}
          style={({ pressed }) => [
            styles.turn,
            pressed && styles.pressed,
            !props.ready && styles.disabled,
          ]}
        >
          <Icon name="left" size={30} />
          <Text style={styles.word}>Back</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Next slide"
          disabled={!props.ready}
          onPress={() => go("right")}
          style={({ pressed }) => [
            styles.turn,
            styles.next,
            pressed && styles.pressed,
            !props.ready && styles.disabled,
          ]}
        >
          <Icon name="right" size={36} tint={color.onMint} />
          <Text style={[styles.word, styles.nextWord]}>Next</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  panel: { gap: 12, padding: 16, borderRadius: 30, backgroundColor: color.panel },
  top: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 12 },
  title: { flex: 1, paddingLeft: 4, color: color.text, fontSize: 16, fontWeight: "600" },
  timer: { minHeight: 36, flexDirection: "row", alignItems: "center", gap: 8 },
  time: { color: color.text, fontSize: 22, fontWeight: "600", fontVariant: ["tabular-nums"] },
  close: { width: 36, height: 36, alignItems: "center", justifyContent: "center" },
  row: { flexDirection: "row", gap: 10 },
  turn: {
    flex: 1,
    height: 132,
    alignItems: "center",
    justifyContent: "center",
    gap: 8,
    borderRadius: 24,
    backgroundColor: color.raised,
  },
  next: { flex: 2, backgroundColor: color.mint },
  word: { color: color.text, fontSize: 16, fontWeight: "600" },
  nextWord: { color: color.onMint },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
});
