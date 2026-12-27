import { useRef, type ComponentRef, type ReactNode } from "react";
import {
  Animated,
  Platform,
  StyleSheet,
  Text,
  View,
  type GestureResponderEvent,
} from "react-native";
import Svg, { Circle, Path } from "react-native-svg";
import { tick } from "./feel";
import { Trackpad, type Touch } from "./gestures";
import type { Message } from "./link";
import { color } from "./theme";

const GLOW = 132;

const touches = (event: GestureResponderEvent): Touch[] =>
  Array.from(event.nativeEvent.touches, (touch) => ({
    id: touch.identifier,
    x: touch.pageX,
    y: touch.pageY,
  }));
/** When the finger moved, which is steadier than when this code got to run. */
const when = (event: GestureResponderEvent) => Number(event.nativeEvent.timestamp) || Date.now();

/** The trackpad surface: empty glass, with a light that follows the finger. */
export function Pad(props: {
  pad: Trackpad;
  ready: boolean;
  hints: boolean;
  onUsed: () => void;
  onAction: (message: Message) => void;
  children?: ReactNode;
}) {
  const { pad } = props;
  const view = useRef<ComponentRef<typeof View>>(null);
  const corner = useRef({ x: 0, y: 0 });
  const place = useRef(new Animated.ValueXY()).current;
  const light = useRef(new Animated.Value(0)).current;

  const follow = (list: Touch[]) => {
    if (!list.length) return;
    // Between two fingers, the light sits in the middle.
    const x = list.reduce((sum, touch) => sum + touch.x, 0) / list.length;
    const y = list.reduce((sum, touch) => sum + touch.y, 0) / list.length;
    place.setValue({ x: x - corner.current.x - GLOW / 2, y: y - corner.current.y - GLOW / 2 });
  };
  const fade = (to: number) =>
    Animated.timing(light, {
      toValue: to,
      duration: to ? 90 : 320,
      useNativeDriver: false,
    }).start();
  const end = (event: GestureResponderEvent, cancelled = false) => {
    const left = touches(event);
    pad.end(left, when(event), cancelled);
    if (left.length) return follow(left);
    fade(0);
  };

  return (
    <View
      ref={view}
      style={[styles.pad, props.ready && styles.ready]}
      onLayout={() => view.current?.measureInWindow((x, y) => (corner.current = { x, y }))}
      accessible
      accessibilityLabel="Trackpad"
      accessibilityActions={[
        { name: "activate", label: "Click" },
        { name: "longpress", label: "Right click" },
      ]}
      onAccessibilityAction={({ nativeEvent }) =>
        props.onAction({ t: "click", b: nativeEvent.actionName === "longpress" ? "right" : "left" })
      }
      onTouchStart={(event) => {
        const list = touches(event);
        pad.start(list, when(event));
        follow(list);
        fade(1);
        props.onUsed();
      }}
      onTouchMove={(event) => {
        const list = touches(event);
        pad.moved(list, when(event));
        follow(list);
      }}
      onTouchEnd={(event) => end(event)}
      onTouchCancel={(event) => end(event, true)}
    >
      <Svg style={StyleSheet.absoluteFill} viewBox="0 0 366 500" preserveAspectRatio="xMidYMin slice" pointerEvents="none">
        <Circle cx={236} cy={190} r={150} fill={props.ready ? "#1d49cc" : "#1a1a18"} />
        <Circle cx={236} cy={190} r={92} fill={props.ready ? color.deep : color.ground} />
        {props.hints && <Path d="M214 150v88l23-20 17 38 18-8-17-36h31z" fill={color.text} />}
      </Svg>
      <Animated.View
        pointerEvents="none"
        style={[styles.glow, { opacity: light, transform: place.getTranslateTransform() }]}
      >
        <View style={styles.halo} />
        <View style={styles.core} />
      </Animated.View>
      {props.hints && (
        <View style={styles.hints} pointerEvents="none">
          <Text style={styles.first}>Slide to move</Text>
          <Text style={styles.then}>
            Tap to click, two fingers to scroll and pinch. Tap with two fingers to right-click. Tap, then hold to drag.
          </Text>
        </View>
      )}
      {props.children}
    </View>
  );
}

/** Makes taps and drags felt as well as seen. */
export function felt(message: Message) {
  if (message.t === "click") tick(message.b === "right");
  else if (message.t === "hold" && message.on) tick(true);
  else if (message.t === "swipe") tick(true);
  else if (message.t === "zoom") tick();
}

const styles = StyleSheet.create({
  pad: {
    flex: 1,
    minHeight: 120,
    overflow: "hidden",
    borderRadius: 28,
    backgroundColor: color.panel,
    ...(Platform.OS === "web" ? { touchAction: "none", userSelect: "none" } : null),
  } as object,
  ready: { backgroundColor: color.blue },
  glow: {
    position: "absolute",
    left: 0,
    top: 0,
    width: GLOW,
    height: GLOW,
    alignItems: "center",
    justifyContent: "center",
  },
  halo: {
    position: "absolute",
    width: GLOW,
    height: GLOW,
    borderRadius: GLOW / 2,
    backgroundColor: "#ffffff24",
  },
  core: { width: 58, height: 58, borderRadius: 29, backgroundColor: "#ffffff59" },
  hints: { flex: 1, justifyContent: "flex-end", gap: 8, padding: 24 },
  first: { color: color.text, fontSize: 30, lineHeight: 34, fontWeight: "800", letterSpacing: -0.7 },
  then: { color: color.text, fontSize: 16, lineHeight: 23 },
});
