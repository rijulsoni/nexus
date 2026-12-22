import * as Clipboard from "expo-clipboard";
import * as Device from "expo-device";
import { useKeepAwake } from "expo-keep-awake";
import { useEffect, useRef, useState } from "react";
import {
  AppState,
  BackHandler,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { openFile, pick } from "./files";
import { Dock, ShareSheet } from "./Dock";
import { Trackpad } from "./gestures";
import { Icon } from "./icons";
import { felt, Pad } from "./Pad";
import { Link, type Key, type Message, type State, type Target } from "./link";
import { randomSecret } from "./random";
import { Button, color } from "./theme";

const KEYS: [Key, string, string][] = [
  ["escape", "esc", "Escape"],
  ["tab", "tab", "Tab"],
  ["left", "←", "Left arrow"],
  ["up", "↑", "Up arrow"],
  ["down", "↓", "Down arrow"],
  ["right", "→", "Right arrow"],
  ["backspace", "⌫", "Delete"],
  ["enter", "↵", "Return"],
];

export function Control(props: { target: Target; onLeave: (reason?: string) => void }) {
  useKeepAwake();
  const insets = useSafeAreaInsets();
  const { target, onLeave } = props;
  const [state, setState] = useState<State>({ kind: "connecting" });
  const [typing, setTyping] = useState(false);
  const [text, setText] = useState("");
  const [note, setNote] = useState<string>();
  const [sharing, setSharing] = useState(false);
  const [hints, setHints] = useState(true);
  const [sending, setSending] = useState<{ title: string; part: number }>();
  const stopSending = useRef(false);
  const link = useRef<Link>(null);
  const leave = useRef(onLeave);
  leave.current = onLeave;
  const ready = state.kind === "ready";

  const pad = useRef(
    new Trackpad((message) => {
      link.current?.send(message);
      felt(message);
    }),
  ).current;
  const send = (message: Message) => {
    pad.stop();
    return link.current?.send(message) ?? false;
  };

  useEffect(() => {
    const active = new Link(
      target,
      Device.deviceName ?? Device.modelName ?? "Phone",
      randomSecret,
      (next) => {
        if (next.kind === "refused") {
          leave.current("That code has expired. Scan the new one on the computer.");
        } else setState(next);
      },
      (reply) => {
        if (reply.t === "error") return setNote(reply.s);
        Clipboard.setStringAsync(reply.s).then(
          () => setNote("Copied the computer’s text to this phone."),
          () => setNote("Couldn’t copy to this phone."),
        );
      },
    );
    link.current = active;
    const app = AppState.addEventListener("change", (now) => {
      if (now === "active") active.wake();
    });
    let before = 0;
    let frame = requestAnimationFrame(function tick(now) {
      pad.glide(before ? Math.min(50, now - before) : 16);
      before = now;
      frame = requestAnimationFrame(tick);
    });
    return () => {
      cancelAnimationFrame(frame);
      app.remove();
      active.close();
      link.current = null;
    };
  }, [target, pad]);

  // The phone's back gesture closes what is open instead of leaving the app.
  useEffect(() => {
    if (!sharing && !typing) return;
    const back = BackHandler.addEventListener("hardwareBackPress", () => {
      setSharing(false);
      setTyping(false);
      return true;
    });
    return () => back.remove();
  }, [sharing, typing]);

  useEffect(() => {
    if (!note) return;
    const timer = setTimeout(() => setNote(undefined), 3500);
    return () => clearTimeout(timer);
  }, [note]);

  async function sendClipboard() {
    const s = await Clipboard.getStringAsync().catch(() => "");
    if (!s) return setNote("This phone’s clipboard has no text.");
    if (new TextEncoder().encode(s).length > 32 * 1024) return setNote("That text is too long.");
    if (send({ t: "setclip", s })) setNote("Sent. Paste it on the computer.");
  }

  async function sendFiles(kind: "photo" | "file") {
    stopSending.current = false;
    const saved: string[] = [];
    try {
      const files = await pick(kind);
      for (const [index, picked] of files.entries()) {
        const active = link.current;
        if (!active || stopSending.current) break;
        const count = files.length > 1 ? ` (${index + 1} of ${files.length})` : "";
        const title = `${picked.name}${count}`;
        setSending({ title, part: 0 });
        const source = await openFile(picked);
        try {
          let shown = -1;
          const progress = (part: number) => {
            const percent = Math.floor(part * 100);
            if (percent !== shown) setSending({ title, part });
            shown = percent;
          };
          saved.push(await active.sendFile(source, progress, () => stopSending.current));
        } finally {
          source.close();
        }
      }
      if (saved.length)
        setNote(`${saved.length > 1 ? `${saved.length} files are` : `${saved[0]} is`} in Downloads on the computer.`);
    } catch (reason) {
      const why = reason instanceof Error ? reason.message : "Couldn’t send.";
      setNote(saved.length ? `${why} ${saved.length} sent before that.` : why);
    }
    setSending(undefined);
  }

  function sendText() {
    if (send({ t: "text", s: text })) setText("");
  }

  function share(what: "photo" | "file" | "copy" | "fetch") {
    setSharing(false);
    if (what === "copy") void sendClipboard();
    else if (what === "fetch") send({ t: "getclip" });
    else if (sending) setNote("Wait for the last file to finish.");
    else void sendFiles(what);
  }

  const trouble = state.kind === "retrying" ? `${state.reason} Reconnecting…` : "Connecting…";

  return (
    <View style={styles.screen}>
      <KeyboardAvoidingView
        style={[styles.body, { paddingTop: insets.top + 8, paddingBottom: insets.bottom + 12 }]}
        behavior={Platform.OS === "ios" ? "padding" : "height"}
      >
        <View style={styles.header}>
          <View style={[styles.dot, ready && styles.dotLive]} />
          <Text style={styles.name} numberOfLines={1} accessibilityLiveRegion="polite">
            {ready ? state.computer : trouble}
          </Text>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Disconnect"
            hitSlop={8}
            onPress={() => onLeave()}
            style={({ pressed }) => [styles.leave, pressed && styles.pressed]}
          >
            <Icon name="close" size={20} tint={color.soft} />
          </Pressable>
        </View>

        <Pad
          pad={pad}
          ready={ready}
          hints={hints && !typing}
          onUsed={() => setHints(false)}
          onAction={send}
        >
          {note && !sending && (
            <View style={styles.toast} pointerEvents="none">
              <Text style={styles.toastText} accessibilityLiveRegion="polite">
                {note}
              </Text>
            </View>
          )}
        </Pad>

        {sending && (
          <View style={styles.sending}>
            <View style={styles.sendingWords}>
              <Text style={styles.sendingName} numberOfLines={1}>
                {sending.title}
              </Text>
              <View style={styles.track}>
                <View style={[styles.done, { width: `${Math.round(sending.part * 100)}%` }]} />
              </View>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Stop sending"
              hitSlop={8}
              onPress={() => (stopSending.current = true)}
              style={({ pressed }) => [styles.leave, pressed && styles.pressed]}
            >
              <Icon name="close" size={20} tint={color.soft} />
            </Pressable>
          </View>
        )}

        {typing ? (
          <>
            <View style={styles.row}>
              {KEYS.map(([k, label, name]) => (
                <Button
                  key={k}
                  label={label}
                  name={name}
                  disabled={!ready}
                  onPress={() => send({ t: "key", k })}
                  style={styles.key}
                />
              ))}
            </View>
            <View style={styles.row}>
              <TextInput
                style={styles.input}
                value={text}
                onChangeText={setText}
                placeholder="Type, then send"
                placeholderTextColor={color.soft}
                accessibilityLabel="Text for the computer"
                maxLength={4000}
                autoFocus
                returnKeyType="send"
                submitBehavior="submit"
                onSubmitEditing={() => text && sendText()}
              />
              {text ? (
                <Button primary label="Send" disabled={!ready} onPress={sendText} />
              ) : (
                <Button label="Done" onPress={() => setTyping(false)} />
              )}
            </View>
          </>
        ) : (
          <Dock
            ready={ready}
            send={send}
            onKeyboard={() => setTyping(true)}
            onShare={() => setSharing(true)}
          />
        )}
      </KeyboardAvoidingView>
      {sharing && (
        <ShareSheet bottom={insets.bottom} onClose={() => setSharing(false)} onPick={share} />
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: color.ground },
  body: { flex: 1, gap: 12, paddingHorizontal: 14 },
  header: { flexDirection: "row", alignItems: "center", gap: 10, paddingLeft: 8 },
  dot: { width: 9, height: 9, borderRadius: 5, backgroundColor: color.warn },
  dotLive: { backgroundColor: color.mint },
  name: { flex: 1, color: color.text, fontSize: 16, fontWeight: "600" },
  leave: { width: 40, height: 40, alignItems: "center", justifyContent: "center" },
  pressed: { opacity: 0.5 },
  toast: { position: "absolute", left: 16, right: 16, top: 16, alignItems: "center" },
  toastText: {
    overflow: "hidden",
    paddingHorizontal: 16,
    paddingVertical: 10,
    borderRadius: 18,
    color: color.text,
    backgroundColor: color.raised,
    fontSize: 15,
    lineHeight: 21,
    textAlign: "center",
  },
  sending: { flexDirection: "row", alignItems: "center", gap: 8, paddingLeft: 8 },
  sendingWords: { flex: 1, gap: 8 },
  sendingName: { color: color.text, fontSize: 14 },
  track: { height: 5, borderRadius: 3, overflow: "hidden", backgroundColor: color.raised },
  done: { height: 5, borderRadius: 3, backgroundColor: color.mint },
  row: { flexDirection: "row", gap: 8 },
  key: { flex: 1, minHeight: 46, paddingHorizontal: 0 },
  input: {
    flex: 1,
    minWidth: 0,
    minHeight: 48,
    paddingHorizontal: 14,
    borderRadius: 14,
    fontSize: 16,
    color: color.text,
    backgroundColor: color.panel,
  },
});
