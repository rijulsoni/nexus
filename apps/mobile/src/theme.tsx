import { Pressable, StyleSheet, Text, type StyleProp, type ViewStyle } from "react-native";

export const color = {
  ground: "#0f171d",
  panel: "#1a2630",
  raised: "#263541",
  line: "#33454f",
  text: "#eef4f6",
  soft: "#a3b4bf",
  mint: "#5ff0be",
  onMint: "#06241a",
  warn: "#ffb59f",
};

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
  button: {
    minHeight: 48,
    paddingHorizontal: 16,
    borderRadius: 14,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: color.raised,
  },
  primary: { backgroundColor: color.mint },
  pressed: { opacity: 0.65 },
  disabled: { opacity: 0.4 },
  label: { color: color.text, fontSize: 16, fontWeight: "600" },
  primaryLabel: { color: color.onMint },
});
