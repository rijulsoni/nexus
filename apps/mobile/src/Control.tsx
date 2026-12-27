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
import { discard, openArrivals, receive, saveArrivals, type Arrival } from "./arrivals";
import { openFile, pick } from "./files";
import { AirMouse } from "./AirMouse";
import { Apps } from "./Apps";
import { Dock, MorePage, type Choice } from "./Dock";
import { Folders } from "./Folders";
import { Trackpad } from "./gestures";
import { Icon } from "./icons";
import { Media } from "./Media";
import { Screen, type ScreenHandle } from "./Screen";
import { Slides } from "./Slides";
import { felt, Pad } from "./Pad";
import { Link, type Found, type Item, type Key, type Listing, type Message, type State, type Target } from "./link";
import { randomSecret } from "./random";
import { Button, Close, color, Tile } from "./theme";
import { edits } from "./typing";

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

/** How typing reaches the computer. Kept while the app is open, across connections. */
let lastLive = true;

export function Control(props: { target: Target; onLeave: (reason?: string) => void }) {
  useKeepAwake();
  const insets = useSafeAreaInsets();
  const { target, onLeave } = props;
  const [state, setState] = useState<State>({ kind: "connecting" });
  const [typing, setTyping] = useState(false);
  const [text, setText] = useState("");
  const [live, setLive] = useState(lastLive);
  /** The same as `live`, for callbacks made before it changed. */
  const isLive = useRef(live);
  /** What the computer has been given of the text in the field. */
  const typed = useRef("");
  const [note, setNote] = useState<string>();
  const [more, setMore] = useState(false);
  /** The computer's apps, once they were asked for. */
  const [apps, setApps] = useState<string[]>();
  const [choosing, setChoosing] = useState(false);
  /** Its power choices are open from the beginning. */
  const [powering, setPowering] = useState(false);
  /** The computer's folders. They stay as they were when closed and opened again. */
  const [browsing, setBrowsing] = useState(false);
  const [listing, setListing] = useState<Listing>();
  /** Instead of the folder, once something was searched. */
  const [found, setFound] = useState<Found>();
  const [looking, setLooking] = useState<"folder" | "search">();
  const [refused, setTrouble] = useState<string>();
  const [panel, setPanel] = useState<"media" | "slides" | "air">();
  /** The computer's screen instead of the trackpad. */
  const [watching, setWatching] = useState(false);
  const [wide, setWide] = useState(false);
  const screen = useRef<ScreenHandle>(null);
  const explained = useRef(false);
  const skipped = useRef(false);
  const [hints, setHints] = useState(true);
  const [sending, setSending] = useState<{ title: string; part: number }>();
  const stopSending = useRef(false);
  const [receiving, setReceiving] = useState<{ title: string; part: number }>();
  /** Between two files that belong together. */
  const pause = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [arrivals, setArrivals] = useState<Arrival[]>([]);
  const [saving, setSaving] = useState(false);
  const link = useRef<Link>(null);
  const leave = useRef(onLeave);
  leave.current = onLeave;
  const ready = state.kind === "ready";
  const able = state.kind === "ready" && state.find;

  const forget = () => {
    // A draft that waits for Send stays until it is sent.
    if (!isLive.current) return;
    typed.current = "";
    setText("");
  };
  const pad = useRef(
    new Trackpad((message) => {
      link.current?.send(message);
      felt(message);
      // After a click the cursor is somewhere else, so nothing typed before can be corrected.
      if (message.t === "click" || message.t === "hold") forget();
    }),
  ).current;
  const send = (message: Message) => {
    pad.stop();
    if (message.t === "key" || message.t === "swipe" || message.t === "click") forget();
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
        if (reply.t === "apps") return setApps(reply.names);
        if (reply.t === "found") {
          setLooking(undefined);
          return setFound(reply);
        }
        if (reply.t === "folder") {
          setLooking(undefined);
          setTrouble(undefined);
          setFound(undefined);
          return setListing((now) =>
            reply.from && now?.folder === reply.folder && now.entries.length === reply.from
              ? { ...reply, entries: [...now.entries, ...reply.entries] }
              : reply,
          );
        }
        if (reply.t === "nofolder") {
          setLooking(undefined);
          return setTrouble(`${reply.s[0].toUpperCase()}${reply.s.slice(1).replace(/\.$/, "")}.`);
        }
        if (reply.t === "screen") return screen.current?.begin(reply.k, reply.n ?? 1);
        if (reply.t === "screenoff") return look(false, reply.s);
        Clipboard.setStringAsync(reply.s).then(
          () => setNote("Copied the computer’s text to this phone."),
          () => setNote("Couldn’t copy to this phone."),
        );
      },
      async (name, size, { within, left }) => {
        const title = left ? `${name} (${left} more)` : name;
        clearTimeout(pause.current);
        setReceiving({ title, part: 0 });
        try {
          const sink = await receive(name, size, within, (arrival) =>
            setArrivals((now) => [...now, arrival]),
          );
          let received = 0;
          let shown = 0;
          return {
            write: async (piece) => {
              await sink.write(piece);
              received += piece.length;
              const percent = Math.floor((received * 100) / size);
              if (percent !== shown) setReceiving({ title, part: received / size });
              shown = percent;
            },
            finish: async () => {
              await sink.finish();
              // The next one follows at once, unless the computer cannot read it.
              if (left) pause.current = setTimeout(() => setReceiving(undefined), 3000);
              else setReceiving(undefined);
            },
            cancel: () => {
              setReceiving(undefined);
              sink.cancel();
            },
          };
        } catch (reason) {
          setReceiving(undefined);
          if (__DEV__) console.log("[receive] failed:", reason);
          setNote(`Couldn’t take ${name}.`);
          throw reason;
        }
      },
      (sealed) => screen.current?.picture(sealed),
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
    if (!more && !typing && !panel && !choosing && !browsing && !watching) return;
    const back = BackHandler.addEventListener("hardwareBackPress", () => {
      if (choosing) setChoosing(false);
      else if (browsing) up();
      else if (more) setMore(false);
      else if (typing || panel) {
        setTyping(false);
        setPanel(undefined);
      } else if (wide) setWide(false);
      else look(false);
      return true;
    });
    return () => back.remove();
  }, [more, typing, panel, choosing, browsing, listing, found, looking, watching, wide]);

  // Text from before a dropped connection may or may not have arrived.
  useEffect(() => {
    if (!ready) forget();
    // The answer went with the connection.
    setLooking(undefined);
    if (!ready) {
      clearTimeout(pause.current);
      setReceiving(undefined);
    }
  }, [ready]);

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

  async function keep(how: "open" | "save") {
    if (saving) return;
    setSaving(true);
    try {
      if (how === "open") await openArrivals(arrivals);
      else if (await saveArrivals(arrivals)) {
        const saved = arrivals;
        setArrivals((now) => now.filter((file) => !saved.includes(file)));
        // In a browser the download may still be reading it.
        if (Platform.OS !== "web") discard(saved);
        setNote(saved.length > 1 ? `Saved ${saved.length} files.` : `Saved ${saved[0].name}.`);
      }
    } catch (reason) {
      if (__DEV__) console.log(`[receive] ${how} failed:`, reason);
      setNote(
        how === "open"
          ? "No app on this phone opens that. Save it instead."
          : "Couldn’t save there. Pick another folder.",
      );
    }
    setSaving(false);
  }

  function changeLive(next: boolean) {
    if (next === live) return;
    // What was typed live is already on the computer, so it must not be sent again.
    forget();
    lastLive = isLive.current = next;
    setLive(next);
    // Going live shows the draft on the computer, like everything typed from now on.
    if (next) type(text);
  }

  function submit() {
    if (live) send({ t: "key", k: "enter" });
    else if (text && send({ t: "text", s: text })) setText("");
  }

  function type(next: string) {
    if (!isLive.current) return setText(next);
    const { erase, add } = edits(typed.current, next);
    typed.current = next;
    setText(next);
    for (let i = 0; i < erase; i++) link.current?.send({ t: "key", k: "backspace" });
    if (add) link.current?.send({ t: "text", s: add });
  }

  function look(on: boolean, why?: string) {
    setWatching(on);
    setWide(false);
    if (why) setNote(why);
  }

  /** From the screen, where a click may put the cursor somewhere else as well. */
  function touched(message: Message) {
    if (message.t === "click" || message.t === "hold") forget();
    return link.current?.send(message) ?? false;
  }

  /** Asks for a folder. The one that is shown stays until the answer. */
  function lookInto(p: string, n = "", from = 0) {
    // The computer stops a search by itself then.
    if (looking === "folder") return;
    setTrouble(undefined);
    setLooking(send({ t: "look", p, n, from }) ? "folder" : undefined);
  }
  function find(s: string) {
    if (looking === "folder") return;
    setTrouble(undefined);
    setLooking(send({ t: "find", p: found ? found.folder : (listing?.folder ?? ""), s }) ? "search" : undefined);
  }
  function up() {
    // Back from a search to the folder that it began in.
    if (found) setFound(undefined);
    else if (listing?.folder) lookInto(listing.parent);
    else setBrowsing(false);
  }
  function take(folder: string, items: Item[]) {
    if (receiving && !able) return setTrouble("Wait for the last file to arrive.");
    for (const { p, n } of items) if (!send({ t: "take", p: p ?? folder, n: p ? "" : n })) return;
    setBrowsing(false);
    setNote(items.length > 1 ? "Getting them…" : `Getting ${items[0].n}…`);
  }

  function choose(what: Choice) {
    setMore(false);
    if (what === "files") {
      if (state.kind === "ready" && !state.files)
        return setNote("Update NEXUS on the computer to see its files.");
      setBrowsing(true);
      // What was found stays. A folder is asked for again, because files come and go.
      if (found) return;
      return lookInto(listing?.folder ?? "");
    }
    if (what === "screen") {
      if (state.kind === "ready" && !state.screen)
        return setNote("Update NEXUS on the computer to see its screen.");
      look(true);
      if (!explained.current) setNote("Tap to click, hold to right-click or drag, pinch to zoom.");
      explained.current = true;
    } else if (what === "apps" || what === "power") {
      setPowering(what === "power");
      setChoosing(true);
      // Asked again each time, because apps come and go. The last list shows meanwhile.
      send({ t: "apps" });
    } else if (what === "media" || what === "slides" || what === "air") setPanel(what);
    else if (what === "copy") void sendClipboard();
    else if (what === "fetch") send({ t: "getclip" });
    else if (sending) setNote("Wait for the last file to finish.");
    else void sendFiles(what);
  }

  /** Its name stays while the connection is made again. */
  const computer = useRef("Your computer");
  if (state.kind === "ready") computer.current = state.computer;
  const trouble = state.kind === "retrying" ? `${state.reason} Reconnecting…` : "Connecting…";

  /** Nothing but the computer's screen. */
  const full = watching && wide;
  const toast = note && !sending && (
    <View style={styles.toast} pointerEvents="none">
      <Text style={styles.toastText} accessibilityLiveRegion="polite">
        {note}
      </Text>
    </View>
  );

  return (
    <View style={styles.screen}>
      <KeyboardAvoidingView
        style={[
          styles.body,
          full ? [styles.full, { paddingLeft: insets.left, paddingRight: insets.right }] : { paddingTop: insets.top + 8, paddingBottom: insets.bottom + 12 },
        ]}
        // After turning, Android can still take away the height of a keyboard that is gone.
        enabled={!full}
        behavior={Platform.OS === "ios" ? "padding" : "height"}
      >
        {!full && <View style={styles.header}>
          <Tile icon="screen" back={ready ? color.blue : color.raised} />
          <View style={styles.who}>
            <Text style={styles.name} numberOfLines={1}>
              {state.kind === "ready" ? state.computer : computer.current}
            </Text>
            <Text style={[styles.state, ready && styles.live]} numberOfLines={2} accessibilityLiveRegion="polite">
              {ready ? "Connected" : trouble}
            </Text>
          </View>
          <Close label={watching ? "Close the screen" : "Disconnect"} onPress={() => (watching ? look(false) : onLeave())} />
        </View>}

        {!watching && (
          <Pad
            pad={pad}
            ready={ready}
            hints={hints && !typing}
            onUsed={() => setHints(false)}
            onAction={send}
          >
            {toast}
          </Pad>
        )}
        {watching && (
          <Screen
            ref={screen}
            ready={ready}
            able={state.kind === "ready" && state.hear}
            wide={wide}
            send={touched}
            onWide={setWide}
            onKeyboard={() => {
              setWide(false);
              setTyping(true);
            }}
            onClose={(why) => look(false, why)}
            onNote={setNote}
          >
            {toast}
          </Screen>
        )}

        {sending && !full && (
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

        {receiving && !full && (
          <View style={styles.sending}>
            <View style={styles.sendingWords}>
              <Text style={styles.sendingName} numberOfLines={1}>
                Receiving {receiving.title}
              </Text>
              <View style={styles.track}>
                <View style={[styles.done, { width: `${Math.round(receiving.part * 100)}%` }]} />
              </View>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Stop receiving"
              hitSlop={8}
              onPress={() => {
                // The others first, so that none of them begins.
                if (able) send({ t: "untake" });
                link.current?.refuseFile();
              }}
              style={({ pressed }) => [styles.leave, pressed && styles.pressed]}
            >
              <Icon name="close" size={20} tint={color.soft} />
            </Pressable>
          </View>
        )}

        {arrivals.length > 0 && !receiving && !full && (
          <View style={styles.arrived}>
            <View style={styles.arrivedWords}>
              <Icon name="toPhone" size={24} tint={color.accent} />
              <Text style={styles.arrivedName} numberOfLines={2} accessibilityLiveRegion="polite">
                {arrivals.length > 1
                  ? `${arrivals.length} files arrived`
                  : `${arrivals[0].name} arrived`}
              </Text>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Don’t keep"
                hitSlop={8}
                disabled={saving}
                onPress={() => {
                  discard(arrivals);
                  setArrivals([]);
                }}
                style={({ pressed }) => [styles.leave, pressed && styles.pressed]}
              >
                <Icon name="close" size={20} tint={color.soft} />
              </Pressable>
            </View>
            <View style={styles.row}>
              {(arrivals.length === 1 || Platform.OS === "ios") && (
                <Button
                  label={Platform.OS === "ios" ? "Open or save" : "Open"}
                  primary={Platform.OS === "ios"}
                  disabled={saving}
                  onPress={() => void keep("open")}
                  style={styles.half}
                />
              )}
              {Platform.OS !== "ios" && (
                <Button
                  primary
                  label={arrivals.length > 1 ? "Save all" : "Save"}
                  disabled={saving}
                  onPress={() => void keep("save")}
                  style={styles.half}
                />
              )}
            </View>
          </View>
        )}

        {full ? null : typing ? (
          <>
            <View style={styles.modes}>
              <View style={styles.switch} accessibilityRole="radiogroup">
                {(
                  [
                    [true, "Live"],
                    [false, "Send"],
                  ] as const
                ).map(([value, label]) => (
                  <Pressable
                    key={label}
                    accessibilityRole="radio"
                    accessibilityLabel={value ? "Type live" : "Type, then send"}
                    accessibilityState={{ checked: live === value }}
                    aria-checked={live === value}
                    onPress={() => changeLive(value)}
                    style={[styles.mode, live === value && styles.modeOn]}
                  >
                    <Text style={[styles.modeText, live === value && styles.modeTextOn]}>
                      {label}
                    </Text>
                  </Pressable>
                ))}
              </View>
              <Text style={styles.modeHint} numberOfLines={2}>
                {live ? "Appears as you type" : "Goes when you press send"}
              </Text>
              <Button
                label="Done"
                style={styles.small}
                onPress={() => {
                  forget();
                  setTyping(false);
                }}
              />
            </View>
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
                onChangeText={type}
                editable={ready}
                placeholder={live ? "Type here, it appears there" : "Write your text"}
                placeholderTextColor={color.soft}
                accessibilityLabel="Text for the computer"
                autoCapitalize="none"
                autoFocus
                returnKeyType={live ? "go" : "send"}
                submitBehavior="submit"
                onSubmitEditing={submit}
              />
              {!live && (
                <Button primary label="Send" disabled={!ready || !text} onPress={submit} />
              )}
            </View>
          </>
        ) : panel === "air" ? (
          <AirMouse ready={ready} send={send} onClose={() => setPanel(undefined)} />
        ) : panel === "slides" ? (
          <Slides ready={ready} send={send} onClose={() => setPanel(undefined)} />
        ) : panel === "media" ? (
          <Media
            ready={ready}
            send={send}
            onClose={() => setPanel(undefined)}
            onSkip={() => {
              if (skipped.current) return;
              skipped.current = true;
              setNote("Nothing moved? Bring the video to the front on the computer and click it once.");
            }}
          />
        ) : (
          <Dock
            ready={ready}
            watching={watching}
            send={send}
            onScreen={() => (watching ? look(false) : choose("screen"))}
            onKeyboard={() => setTyping(true)}
            onMore={() => setMore(true)}
          />
        )}
      </KeyboardAvoidingView>
      {browsing && (
        <Folders
          shown={listing}
          trouble={refused}
          found={found}
          waiting={Boolean(looking)}
          searching={looking === "search"}
          ready={ready}
          able={able}
          onFind={find}
          insets={insets}
          onLook={lookInto}
          onMore={() => listing && lookInto(listing.folder, "", listing.entries.length)}
          onTake={take}
          onUp={up}
          onClose={() => setBrowsing(false)}
        />
      )}
      {choosing && (
        <Apps
          powering={powering}
          names={apps}
          ready={ready}
          insets={insets}
          onClose={() => setChoosing(false)}
          onOpen={(name) => {
            setChoosing(false);
            if (send({ t: "launch", name })) setNote(`Opening ${name}.`);
          }}
          canRestart={state.kind === "ready" && state.power}
          onPower={(what) => {
            setChoosing(false);
            if (what === "lock") send({ t: "lock" });
            else if (send({ t: "power", w: what }))
              setNote(what === "sleep" ? "Going to sleep." : "Restarting. A program with unsaved work can hold it up.");
          }}
        />
      )}
      {more && (
        <MorePage computer={computer.current} insets={insets} onClose={() => setMore(false)} onPick={choose} />
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: color.ground },
  body: { flex: 1, gap: 12, paddingHorizontal: 12 },
  full: { gap: 0, backgroundColor: "#000000" },
  header: { flexDirection: "row", alignItems: "center", gap: 12, paddingHorizontal: 6 },
  who: { flex: 1, minWidth: 0 },
  name: { color: color.text, fontSize: 19, lineHeight: 24, fontWeight: "700" },
  state: { color: color.warn, fontSize: 14, lineHeight: 18 },
  live: { color: color.good },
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
  arrived: { gap: 10, padding: 14, borderRadius: 22, backgroundColor: color.panel },
  arrivedWords: { flexDirection: "row", alignItems: "center", gap: 10 },
  arrivedName: { flex: 1, color: color.text, fontSize: 15, lineHeight: 20 },
  half: { flex: 1 },
  track: { height: 5, borderRadius: 3, overflow: "hidden", backgroundColor: color.raised },
  done: { height: 5, borderRadius: 3, backgroundColor: color.accent },
  row: { flexDirection: "row", gap: 8 },
  modes: { flexDirection: "row", alignItems: "center", gap: 12 },
  switch: { flexDirection: "row", padding: 4, borderRadius: 22, backgroundColor: color.panel },
  mode: { minWidth: 64, minHeight: 38, alignItems: "center", justifyContent: "center", borderRadius: 18 },
  modeOn: { backgroundColor: color.accent },
  modeText: { color: color.soft, fontSize: 15, fontWeight: "600" },
  modeTextOn: { color: color.onAccent },
  modeHint: { flex: 1, color: color.soft, fontSize: 13, lineHeight: 17 },
  small: { minHeight: 44 },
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
