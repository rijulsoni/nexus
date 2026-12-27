import { Pressable, StyleSheet, Text, View, type StyleProp, type ViewStyle } from "react-native";
import { Icon, type IconName } from "./icons";

export const color = {
  ground: "#141414",
  panel: "#1f1f1d",
  raised: "#2b2b29",
  line: "#454541",
  text: "#ffffff",
  soft: "#b9b9b4",
  accent: "#ffffff",
  onAccent: "#141414",
  good: "#8fdcb4",
  warn: "#ffb59f",
  blue: "#2456e6",
  deep: "#173ba8",
  yellow: "#ffc83a",
};

/** A coloured square with a drawing, in front of a name. */
export function Tile(props: { icon: IconName; back?: string; tint?: string; size?: number }) {
  const size = props.size ?? 44;
  return (
    <View style={[styles.tile, { width: size, height: size, backgroundColor: props.back ?? color.blue }]}>
      <Icon name={props.icon} size={size / 2} tint={props.tint} />
    </View>
  );
}

/** Closes what is shown, or leaves. */
export function Close(props: { label: string; disabled?: boolean; onPress: () => void }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.label}
      disabled={props.disabled}
      onPress={props.onPress}
      style={({ pressed }) => [styles.close, pressed && styles.pressed, props.disabled && styles.disabled]}
    >
      <Icon name="close" size={20} />
    </Pressable>
  );
}

export function Button(props: {
  label: string;
  /** Read aloud in place of a label that is only a symbol. */
  name?: string;
  /** Extra explanation for screen readers. */
  hint?: string;
  primary?: boolean;
  disabled?: boolean;
  style?: StyleProp<ViewStyle>;
  onPress: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.name ?? props.label}
      accessibilityHint={props.hint}
      disabled={props.disabled}
      onPress={props.onPress}
      style={({ pressed }) => [
        styles.button,
        props.primary && styles.primary,
        pressed && styles.pressed,
        props.disabled && styles.disabled,
        props.style,
      ]}
    >
      <Text style={[styles.label, props.primary && styles.primaryLabel]} numberOfLines={1}>
        {props.label}
      </Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  tile: { alignItems: "center", justifyContent: "center", borderRadius: 12 },
  close: {
    width: 46,
    height: 46,
    alignItems: "center",
    justifyContent: "center",
    borderRadius: 14,
    backgroundColor: color.raised,
  },
  button: {
    minHeight: 48,
    paddingHorizontal: 16,
    borderRadius: 14,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.raised,
  },
  primary: { backgroundColor: color.accent },
  pressed: { opacity: 0.65 },
  disabled: { opacity: 0.4 },
  label: { color: color.text, fontSize: 16, fontWeight: "600" },
  primaryLabel: { color: color.onAccent },
});
