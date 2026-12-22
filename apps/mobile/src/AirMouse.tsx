import { Accelerometer, Gyroscope } from "expo-sensors";
import { useEffect, useRef, useState } from "react";
import { Platform, Pressable, StyleSheet, Text, View } from "react-native";
import { Air } from "./air";
import { tick } from "./feel";
import { Icon } from "./icons";
import type { Message } from "./link";
import { color } from "./theme";

/** iPhones report the pull of the ground the other way round. */
const UPWARD = Platform.OS === "ios" ? -1 : 1;

/** One large button that turns the phone into a pointer while it is held. */
export function AirMouse(props: {
  ready: boolean;
  send: (message: Message) => void;
  onClose: () => void;
}) {
  const [works, setWorks] = useState(true);
  const [held, setHeld] = useState(false);
  const send = useRef(props.send);
  send.current = props.send;
  const air = useRef(
    new Air((message) => {
      if (message.t === "click") tick();
      send.current(message);
    }),
  ).current;

  useEffect(() => {
    let current = true;
    Gyroscope.isAvailableAsync().then(
      (yes) => current && !yes && setWorks(false),
      () => current && setWorks(false),
    );
    let before = 0;
    const listening: { remove: () => void }[] = [];
    // Without its sensor a phone may throw here, which must not take the trackpad down too.
    try {
      Gyroscope.setUpdateInterval(16);
      Accelerometer.setUpdateInterval(50);
      listening.push(
        Gyroscope.addListener((rate) => {
          air.turned(rate, before ? rate.timestamp - before : 0.016, Date.now());
          before = rate.timestamp;
        }),
        Accelerometer.addListener(({ x, y, z }) =>
          air.gravity({ x: x * UPWARD, y: y * UPWARD, z: z * UPWARD }),
        ),
      );
    } catch {
      setWorks(false);
    }
    return () => {
      current = false;
      for (const sensor of listening) sensor.remove();
      air.cancel();
    };
  }, [air]);

  const letGo = (click: boolean) => {
    if (click) air.release(Date.now());
    else air.cancel();
    setHeld(false);
  };

  return (
    <View style={styles.panel}>
      <View style={styles.top}>
        <Text style={styles.title}>Air mouse</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Right-click"
          disabled={!props.ready}
          onPress={() => {
            tick(true);
            props.send({ t: "click", b: "right" });
          }}
          style={({ pressed }) => [
            styles.right,
            pressed && styles.pressed,
            !props.ready && styles.disabled,
          ]}
        >
          <Text style={styles.rightWord}>Right-click</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close air mouse"
          hitSlop={8}
          onPress={props.onClose}
          style={({ pressed }) => [styles.close, pressed && styles.pressed]}
        >
          <Icon name="close" size={20} tint={color.soft} />
        </Pressable>
      </View>
      {works ? (
        <View
          accessible
          accessibilityRole="button"
          accessibilityLabel="Hold to point, tap to click"
          accessibilityActions={[{ name: "activate", label: "Click" }]}
          onAccessibilityAction={() => props.send({ t: "click", b: "left" })}
          onStartShouldSetResponder={() => props.ready}
          onResponderTerminationRequest={() => false}
          onResponderGrant={() => {
            tick();
            air.press(Date.now());
            setHeld(true);
          }}
          onResponderRelease={() => letGo(true)}
          onResponderTerminate={() => letGo(false)}
          style={[styles.button, held && styles.held, !props.ready && styles.disabled]}
        >
          <Icon name="air" size={38} tint={color.onMint} />
          <Text style={styles.word}>{held ? "Move the phone" : "Hold to point"}</Text>
          <Text style={styles.small}>tap to click</Text>
        </View>
      ) : (
        <Text style={styles.sorry}>
          This phone has no motion sensor for this. The trackpad above works as before.
        </Text>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  panel: { gap: 12, padding: 16, borderRadius: 30, backgroundColor: color.panel },
  top: { flexDirection: "row", alignItems: "center", gap: 12 },
  title: { flex: 1, paddingLeft: 4, color: color.text, fontSize: 16, fontWeight: "600" },
  right: {
    minHeight: 40,
    justifyContent: "center",
    paddingHorizontal: 16,
    borderRadius: 20,
    backgroundColor: color.raised,
  },
  rightWord: { color: color.text, fontSize: 14, fontWeight: "600" },
  close: { width: 36, height: 36, alignItems: "center", justifyContent: "center" },
  button: {
    height: 190,
    alignItems: "center",
    justifyContent: "center",
    gap: 6,
    borderRadius: 26,
    backgroundColor: color.mint,
    ...(Platform.OS === "web" ? { touchAction: "none", userSelect: "none" } : null),
  } as object,
  held: { opacity: 0.8 },
  word: { marginTop: 4, color: color.onMint, fontSize: 19, fontWeight: "700" },
  small: { color: color.onMint, fontSize: 14 },
  sorry: { padding: 8, color: color.soft, fontSize: 15, lineHeight: 21 },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
});
