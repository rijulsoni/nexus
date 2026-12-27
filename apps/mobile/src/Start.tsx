import { CameraView, useCameraPermissions } from "expo-camera";
import { useState } from "react";
import { KeyboardAvoidingView, Platform, StyleSheet, Text, TextInput, View } from "react-native";
import Svg, { Circle, Path, Rect } from "react-native-svg";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Button, color } from "./theme";

export function Start(props: { notice?: string; onCode: (text: string) => boolean }) {
  const insets = useSafeAreaInsets();
  const [permission, ask] = useCameraPermissions();
  const [mode, setMode] = useState<"intro" | "camera" | "paste">("intro");
  const [pasted, setPasted] = useState("");
  const [error, setError] = useState<string>();
  const padding = { paddingTop: insets.top + 12, paddingBottom: insets.bottom + 20 };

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
        <Svg width="100%" height="100%" viewBox="0 0 340 330" preserveAspectRatio="xMidYMid meet">
          <Circle cx={170} cy={165} r={160} fill="#1d49cc" />
          <Rect x={30} y={70} width={250} height={160} rx={14} fill="#10131c" />
          <Rect x={38} y={78} width={234} height={144} rx={8} fill={color.yellow} />
          <Circle cx={222} cy={114} r={18} fill="#fff4cf" />
          <Path d="M38 176c40-32 80-34 118-8s78 20 116-14v60a8 8 0 0 1-8 8H46a8 8 0 0 1-8-8z" fill="#f26a3d" />
          <Path d="M38 198c46-22 88-20 126-5s72 12 108-8v29a8 8 0 0 1-8 8H46a8 8 0 0 1-8-8z" fill="#b8325a" />
          <Path d="M130 230h50l7 30h-64z" fill="#c9d3ea" />
          <Rect x={105} y={258} width={100} height={10} rx={5} fill="#eef2fb" />
          <Rect x={228} y={138} width={84} height={156} rx={18} fill="#10131c" />
          <Rect x={235} y={145} width={70} height={142} rx={12} fill={color.text} />
          <Path d="M259 192v46l12-10.5 9 20 9.5-4.2-9-19h16.5z" fill={color.blue} />
        </Svg>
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
  intro: { paddingHorizontal: 12, justifyContent: "space-between" },
  hero: { flex: 1, minHeight: 120, overflow: "hidden", padding: 18, borderRadius: 28, backgroundColor: color.blue },
  words: { gap: 10, paddingVertical: 26, paddingHorizontal: 10 },
  title: { color: color.text, fontSize: 32, lineHeight: 36, fontWeight: "800", letterSpacing: -0.8 },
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
    backgroundColor: "#141414d9",
  },
  frame: { width: 250, height: 250, borderRadius: 28, borderWidth: 4, borderColor: color.accent },
  wide: { alignSelf: "stretch" },
});
