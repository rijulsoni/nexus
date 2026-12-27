import { useState } from "react";
import { ActivityIndicator, FlatList, KeyboardAvoidingView, Platform, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { tick } from "./feel";
import { Icon } from "./icons";
import type { Found, Item, Listing } from "./link";
import { Button, color } from "./theme";

function size(bytes: number) {
  const units = ["bytes", "KB", "MB", "GB"];
  let unit = 0;
  while (bytes >= 1024 && unit < 3) {
    bytes /= 1024;
    unit++;
  }
  return `${unit && bytes < 10 ? bytes.toFixed(1) : Math.round(bytes)} ${units[unit]}`;
}
/** The parts of a path, on a Mac or a PC. */
const parts = (path: string) => path.split(/[/\\]/).filter(Boolean);
const nameOf = (path: string) => parts(path).pop() ?? path;

/** The folders of the computer. What is tapped or chosen there comes to this phone. */
export function Folders(props: {
  shown?: Listing;
  /** What a search found. It is shown instead. */
  found?: Found;
  /** Why the folder that was asked for is not shown. */
  trouble?: string;
  /** An answer is on its way. */
  waiting: boolean;
  /** That answer is about a search. */
  searching: boolean;
  ready: boolean;
  /** The computer can search, and send several things and whole folders. */
  able: boolean;
  insets: { top: number; bottom: number };
  onLook: (folder: string, name?: string) => void;
  onFind: (words: string) => void;
  onMore: () => void;
  onTake: (folder: string, items: Item[]) => void;
  onUp: () => void;
  onClose: () => void;
}) {
  const { shown, found, waiting, ready, able } = props;
  const folder = found ? found.folder : (shown?.folder ?? "");
  const entries = found?.entries ?? shown?.entries ?? [];
  const [words, setWords] = useState("");
  /** What is chosen, and in which list. Another list begins without any. */
  const [choice, setChoice] = useState<{ of: string; items: Item[] }>();
  const here = found ? `? ${found.words} ${folder}` : folder;
  const chosen = choice?.of === here ? choice.items : undefined;
  // A search gives way to whatever comes next.
  const still = !ready || (waiting && !props.searching);
  const inside = Boolean(found || folder);
  const empty = !ready
    ? "Not connected."
    : waiting || !(shown || found)
      ? "Asking the computer…"
      : props.trouble
        ? ""
        : found
          ? "Nothing has that name."
          : "Nothing is in this folder.";
  const bytes = chosen?.reduce((all, item) => all + (item.s ?? 0), 0) ?? 0;

  function press(item: Item) {
    tick();
    if (chosen) {
      const items = chosen.includes(item) ? chosen.filter((one) => one !== item) : [...chosen, item];
      return setChoice({ of: here, items });
    }
    if (item.s !== undefined) props.onTake(folder, [item]);
    else if (item.p) props.onLook(item.p);
    else props.onLook(folder, item.n);
  }
  return (
    <KeyboardAvoidingView
      style={[styles.screen, { paddingTop: props.insets.top + 8 }]}
      behavior={Platform.OS === "ios" ? "padding" : "height"}
      accessibilityViewIsModal
    >
      <View style={styles.top}>
        {inside && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Back"
            hitSlop={8}
            disabled={still}
            onPress={() => {
              setWords("");
              props.onUp();
            }}
            style={({ pressed }) => [styles.round, pressed && styles.pressed]}
          >
            <Icon name="left" size={22} tint={color.mint} />
          </Pressable>
        )}
        <Text style={[styles.title, !inside && styles.first]} numberOfLines={1}>
          {found ? `“${found.words}”` : inside ? nameOf(folder) : "Files on the computer"}
        </Text>
        {waiting && ready && <ActivityIndicator color={color.mint} />}
        {able && entries.length > 0 && (
          <Pressable
            accessibilityRole="button"
            hitSlop={8}
            onPress={() => {
              tick();
              setChoice(chosen ? undefined : { of: here, items: [] });
            }}
            style={({ pressed }) => [styles.choose, pressed && styles.pressed]}
          >
            <Text style={styles.more}>{chosen ? "Cancel" : "Select"}</Text>
          </Pressable>
        )}
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close files"
          hitSlop={8}
          onPress={props.onClose}
          style={({ pressed }) => [styles.round, pressed && styles.pressed]}
        >
          <Icon name="close" size={20} tint={color.soft} />
        </Pressable>
      </View>
      {able && !chosen && (
        <TextInput
          style={styles.search}
          value={words}
          onChangeText={setWords}
          placeholder={folder ? `Search in ${nameOf(folder)}` : "Search by name"}
          placeholderTextColor={color.soft}
          accessibilityLabel="Search files by name"
          autoCorrect={false}
          autoCapitalize="none"
          maxLength={200}
          returnKeyType="search"
          editable={ready}
          onSubmitEditing={() => words.trim() && !still && props.onFind(words.trim())}
        />
      )}
      {props.trouble && (
        <Text style={styles.trouble} accessibilityLiveRegion="polite">
          {props.trouble}
        </Text>
      )}
      <FlatList
        // Another folder begins at its top.
        key={here}
        style={styles.list}
        data={entries}
        extraData={chosen}
        keyExtractor={(item, index) => `${index} ${item.n}`}
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={{ paddingBottom: chosen ? 16 : props.insets.bottom + 16 }}
        ListEmptyComponent={<Text style={styles.empty}>{empty}</Text>}
        ListFooterComponent={
          found?.more ? (
            <Text style={styles.empty}>There may be more. Write more of the name to find them.</Text>
          ) : !found && shown?.more ? (
            <Pressable
              accessibilityRole="button"
              disabled={still}
              onPress={props.onMore}
              style={({ pressed }) => [styles.item, (pressed || still) && styles.pressed]}
            >
              <Text style={styles.more}>Show more</Text>
            </Pressable>
          ) : undefined
        }
        renderItem={({ item }) => {
          const isFolder = item.s === undefined;
          const on = chosen?.includes(item);
          return (
            <Pressable
              accessibilityRole={chosen ? "checkbox" : "button"}
              accessibilityState={chosen ? { checked: on } : undefined}
              accessibilityLabel={chosen ? item.n : isFolder ? `Open ${item.n}` : `Get ${item.n}`}
              disabled={still}
              onPress={() => press(item)}
              style={({ pressed }) => [styles.item, (pressed || on) && styles.itemPressed]}
            >
              {chosen && (
                <View style={[styles.box, on && styles.boxOn]}>
                  {on && <Icon name="check" size={18} tint={color.ground} />}
                </View>
              )}
              <Icon name={isFolder ? "files" : "file"} size={24} tint={isFolder ? color.mint : color.soft} />
              <View style={styles.words}>
                <Text style={styles.name} numberOfLines={2}>
                  {item.n}
                </Text>
                {found && item.p && (
                  <Text style={styles.size} numberOfLines={1}>
                    in {parts(item.p).at(-2) ?? item.p}
                  </Text>
                )}
              </View>
              {!isFolder ? (
                <Text style={styles.size}>{size(item.s!)}</Text>
              ) : (
                !chosen && <Icon name="right" size={18} tint={color.soft} />
              )}
            </Pressable>
          );
        }}
      />
      {chosen && (
        <View style={{ paddingBottom: props.insets.bottom + 12 }}>
          <Button
            primary
            label={chosen.length ? `Get ${chosen.length}${bytes ? ` (${size(bytes)}${chosen.some((item) => item.s === undefined) ? " and folders" : ""})` : ""}` : "Select files or folders"}
            disabled={!ready || !chosen.length}
            onPress={() => {
              tick();
              setChoice(undefined);
              props.onTake(folder, chosen);
            }}
          />
        </View>
      )}
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  screen: { ...StyleSheet.absoluteFill, gap: 12, paddingHorizontal: 14, backgroundColor: color.ground },
  top: { flexDirection: "row", alignItems: "center", gap: 10 },
  title: { flex: 1, color: color.text, fontSize: 22, fontWeight: "700" },
  first: { paddingLeft: 8 },
  round: { width: 40, height: 40, alignItems: "center", justifyContent: "center" },
  choose: { minHeight: 40, justifyContent: "center", paddingHorizontal: 6 },
  search: {
    minHeight: 48,
    paddingHorizontal: 16,
    borderRadius: 16,
    fontSize: 16,
    color: color.text,
    backgroundColor: color.panel,
  },
  trouble: { padding: 14, borderRadius: 18, color: color.text, fontSize: 15, lineHeight: 21, backgroundColor: color.panel },
  list: { flex: 1 },
  item: { minHeight: 56, flexDirection: "row", alignItems: "center", gap: 14, paddingHorizontal: 12, borderRadius: 14 },
  itemPressed: { backgroundColor: color.panel },
  box: { width: 24, height: 24, alignItems: "center", justifyContent: "center", borderRadius: 12, borderWidth: 2, borderColor: color.soft },
  boxOn: { borderColor: color.mint, backgroundColor: color.mint },
  words: { flex: 1 },
  name: { color: color.text, fontSize: 17 },
  size: { color: color.soft, fontSize: 14, fontVariant: ["tabular-nums"] },
  more: { color: color.mint, fontSize: 16, fontWeight: "600" },
  empty: { padding: 12, color: color.soft, fontSize: 15 },
  pressed: { opacity: 0.6 },
});
