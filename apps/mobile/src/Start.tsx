import { CameraView, useCameraPermissions } from "expo-camera";
import { useState } from "react";
import { KeyboardAvoidingView, Platform, StyleSheet, Text, TextInput, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Button, color } from "./theme";

export function Start(props: { notice?: string; onCode: (text: string) => boolean }) {
  const insets = useSafeAreaInsets();
  const [permission, ask] = useCameraPermissions();
  const [mode, setMode] = useState<"intro" | "camera" | "paste">("intro");
  const [pasted, setPasted] = useState("");
  const [error, setError] = useState<string>();
  const padding = { paddingTop: insets.top + 24, paddingBottom: insets.bottom + 20 };

  async function scan() {
    setError(undefined);
    const granted = permission?.granted || (await ask()).granted;
    if (granted) setMode("camera");
    else setError("Allow the camera for this app in your phone’s settings, or paste the link.");
  }

  if (mode === "camera") {
    return (
      <View style={styles.screen}>
        <CameraView
          style={StyleSheet.absoluteFill}
          barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
          onBarcodeScanned={({ data }) => {
            if (!props.onCode(data)) setError("That isn’t a NEXUS code.");
          }}
        />
        <View style={[styles.overlay, padding]} pointerEvents="box-none">
          <Text style={styles.cameraText}>{error ?? "Point at the code on your computer"}</Text>
          <View style={styles.frame} />
          <Button label="Cancel" onPress={() => setMode("intro")} style={styles.wide} />
        </View>
      </View>
    );
  }

  return (
    <KeyboardAvoidingView
      style={[styles.screen, styles.intro, padding]}
      behavior={Platform.OS === "ios" ? "padding" : undefined}
    >
      <View style={styles.hero}>
        <View style={styles.computer}>
          <View style={styles.pointer} />
        </View>
        <View style={styles.phone} />
      </View>
      <View style={styles.words}>
        <Text style={styles.title} accessibilityRole="header">
          Your computer, from your phone
        </Text>
        <Text style={styles.body}>
          On the computer, open NEXUS, choose Phone, then Connect a phone. Both must be on the same
          Wi-Fi.
        </Text>
        {(error ?? props.notice) && <Text style={styles.error}>{error ?? props.notice}</Text>}
      </View>
      {mode === "paste" ? (
        <View style={styles.actions}>
          <TextInput
            style={styles.input}
            value={pasted}
            onChangeText={setPasted}
            placeholder="nexus://phone…"
            placeholderTextColor={color.soft}
            accessibilityLabel="Link from the computer"
            autoCapitalize="none"
            autoCorrect={false}
            autoFocus
          />
          <Button
            primary
            label="Connect"
            disabled={!pasted.trim()}
            onPress={() => {
              if (!props.onCode(pasted)) setError("That isn’t a NEXUS link.");
            }}
          />
          <Button label="Back" onPress={() => setMode("intro")} />
        </View>
      ) : (
        <View style={styles.actions}>
          <Button primary label="Scan code" onPress={() => void scan()} />
          <Button label="Paste a link instead" onPress={() => setMode("paste")} />
        </View>
      )}
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: color.ground },
  intro: { paddingHorizontal: 24, justifyContent: "space-between" },
  hero: { flex: 1, minHeight: 120, alignItems: "center", justifyContent: "center" },
  computer: {
    width: 220,
    height: 138,
    borderRadius: 14,
    borderWidth: 6,
    borderColor: color.raised,
    backgroundColor: "#0d5c74",
  },
  pointer: {
    position: "absolute",
    left: 62,
    top: 44,
    width: 16,
    height: 16,
    borderRadius: 8,
    backgroundColor: color.mint,
  },
  phone: {
    position: "absolute",
    width: 66,
    height: 118,
    borderRadius: 16,
    borderWidth: 5,
    borderColor: color.soft,
    backgroundColor: color.panel,
    transform: [{ translateX: 92 }, { translateY: 44 }],
  },
  words: { gap: 10, paddingVertical: 28 },
  title: { color: color.text, fontSize: 30, lineHeight: 35, fontWeight: "700", letterSpacing: -0.5 },
  body: { color: color.soft, fontSize: 16, lineHeight: 23 },
  error: { color: color.warn, fontSize: 15, lineHeight: 21 },
  actions: { gap: 10 },
  input: {
    minHeight: 48,
    paddingHorizontal: 14,
    borderRadius: 14,
    fontSize: 16,
    color: color.text,
    backgroundColor: color.panel,
  },
  overlay: { flex: 1, alignItems: "center", justifyContent: "space-between", paddingHorizontal: 24 },
  cameraText: {
    overflow: "hidden",
    paddingHorizontal: 16,
    paddingVertical: 10,
    borderRadius: 12,
    fontSize: 16,
    fontWeight: "600",
    color: color.text,
    backgroundColor: "#0f171dcc",
  },
  frame: { width: 250, height: 250, borderRadius: 28, borderWidth: 4, borderColor: color.mint },
  wide: { alignSelf: "stretch" },
});
