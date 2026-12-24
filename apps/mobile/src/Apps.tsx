import { useState } from "react";
import { FlatList, KeyboardAvoidingView, Platform, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { tick } from "./feel";
import { Icon } from "./icons";
import { Button, color } from "./theme";

const POWER = {
  lock: ["Lock", "Someone has to unlock it at the computer."],
  sleep: ["Sleep", "Someone has to wake it at the computer."],
  restart: ["Restart", "Someone has to log in at the computer, and then scan a new code here."],
} as const;
export type Power = keyof typeof POWER;

/** Every app on the computer, with a search, and a way to lock, sleep or restart. */
export function Apps(props: {
  names?: string[];
  ready: boolean;
  insets: { top: number; bottom: number };
  onClose: () => void;
  onOpen: (name: string) => void;
  /** Older computers can only lock. */
  canRestart: boolean;
  onPower: (what: Power) => void;
}) {
  const [search, setSearch] = useState("");
  const [power, setPower] = useState(false);
  const [sure, setSure] = useState<Power>();
  const wanted = search.trim().toLowerCase();
  const names = (props.names ?? []).filter((name) => name.toLowerCase().includes(wanted));
  const empty = !props.ready
    ? "Not connected."
    : props.names
      ? "No app with that name."
      : "Asking the computer…";
  return (
    <KeyboardAvoidingView
      style={[styles.screen, { paddingTop: props.insets.top + 8 }]}
      behavior={Platform.OS === "ios" ? "padding" : "height"}
      accessibilityViewIsModal
    >
      <View style={styles.top}>
        <Text style={styles.title}>Apps</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Lock, sleep or restart"
          accessibilityState={{ expanded: power }}
          disabled={!props.ready}
          onPress={() => {
            tick();
            setPower(!power);
            setSure(undefined);
          }}
          style={({ pressed }) => [
            styles.lock,
            pressed && styles.pressed,
            !props.ready && styles.disabled,
          ]}
        >
          <Icon name="power" size={20} tint={color.mint} />
          <Text style={styles.lockWord}>Power</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close apps"
          hitSlop={8}
          onPress={props.onClose}
          style={({ pressed }) => [styles.close, pressed && styles.pressed]}
        >
          <Icon name="close" size={20} tint={color.soft} />
        </Pressable>
      </View>
      {power && (
        <View style={styles.power}>
          {sure && <Text style={styles.after}>{POWER[sure][1]}</Text>}
          <View style={styles.choices}>
            {sure ? (
              <>
                <Button label="Cancel" style={styles.choice} onPress={() => setSure(undefined)} />
                <Button
                  primary
                  label={POWER[sure][0]}
                  style={styles.choice}
                  disabled={!props.ready}
                  onPress={() => {
                    tick(true);
                    props.onPower(sure);
                  }}
                />
              </>
            ) : (
              (props.canRestart ? (["lock", "sleep", "restart"] as const) : (["lock"] as const)).map((what) => (
                <Button key={what} label={POWER[what][0]} style={styles.choice} onPress={() => setSure(what)} />
              ))
            )}
          </View>
        </View>
      )}
      <TextInput
        style={styles.search}
        value={search}
        onChangeText={setSearch}
        placeholder="Search"
        placeholderTextColor={color.soft}
        accessibilityLabel="Search apps"
        autoCorrect={false}
        autoCapitalize="none"
        returnKeyType="go"
        onSubmitEditing={() => wanted && names.length && props.onOpen(names[0])}
      />
      <FlatList
        data={names}
        keyExtractor={(name) => name}
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={{ paddingBottom: props.insets.bottom + 16 }}
        ListEmptyComponent={<Text style={styles.empty}>{empty}</Text>}
        renderItem={({ item }) => (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Open ${item}`}
            disabled={!props.ready}
            onPress={() => {
              tick();
              props.onOpen(item);
            }}
            style={({ pressed }) => [styles.app, pressed && styles.appPressed]}
          >
            <Text style={styles.name} numberOfLines={1}>
              {item}
            </Text>
          </Pressable>
        )}
      />
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  screen: { ...StyleSheet.absoluteFill, gap: 12, paddingHorizontal: 14, backgroundColor: color.ground },
  top: { flexDirection: "row", alignItems: "center", gap: 10, paddingLeft: 8 },
  title: { flex: 1, color: color.text, fontSize: 22, fontWeight: "700" },
  lock: {
    minHeight: 44,
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    paddingHorizontal: 16,
    borderRadius: 22,
    backgroundColor: color.panel,
  },
  lockWord: { color: color.text, fontSize: 15, fontWeight: "600" },
  power: { gap: 12, padding: 14, borderRadius: 22, backgroundColor: color.panel },
  after: { color: color.text, fontSize: 15, lineHeight: 21 },
  choices: { flexDirection: "row", gap: 8 },
  choice: { flex: 1, paddingHorizontal: 6 },
  close: { width: 40, height: 40, alignItems: "center", justifyContent: "center" },
  search: {
    minHeight: 48,
    paddingHorizontal: 16,
    borderRadius: 16,
    fontSize: 16,
    color: color.text,
    backgroundColor: color.panel,
  },
  app: { minHeight: 54, justifyContent: "center", paddingHorizontal: 12, borderRadius: 14 },
  appPressed: { backgroundColor: color.panel },
  name: { color: color.text, fontSize: 17 },
  empty: { padding: 12, color: color.soft, fontSize: 15 },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
});
