import { ActivityIndicator, FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import { tick } from "./feel";
import { Icon } from "./icons";
import type { Item, Listing } from "./link";
import { color } from "./theme";

function size(bytes: number) {
  const units = ["bytes", "KB", "MB", "GB"];
  let unit = 0;
  while (bytes >= 1024 && unit < 3) {
    bytes /= 1024;
    unit++;
  }
  return `${unit && bytes < 10 ? bytes.toFixed(1) : Math.round(bytes)} ${units[unit]}`;
}
/** The last part of a path, on a Mac or a PC. */
const nameOf = (path: string) => path.split(/[/\\]/).filter(Boolean).pop() ?? path;

/** The folders of the computer. A tap on a file brings it to this phone. */
export function Folders(props: {
  shown?: Listing;
  /** Why the folder that was asked for is not shown. */
  trouble?: string;
  /** An answer is on its way. */
  waiting: boolean;
  ready: boolean;
  insets: { top: number; bottom: number };
  onLook: (folder: string, name?: string) => void;
  onMore: () => void;
  onTake: (folder: string, file: Item) => void;
  onUp: () => void;
  onClose: () => void;
}) {
  const { shown, waiting, ready } = props;
  const still = !ready || waiting;
  const inside = Boolean(shown?.folder);
  const empty = !ready ? "Not connected." : waiting || !shown ? "Asking the computer…" : props.trouble ? "" : "Nothing is in this folder.";
  return (
    <View style={[styles.screen, { paddingTop: props.insets.top + 8 }]} accessibilityViewIsModal>
      <View style={styles.top}>
        {inside && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Back"
            hitSlop={8}
            disabled={still}
            onPress={props.onUp}
            style={({ pressed }) => [styles.round, pressed && styles.pressed]}
          >
            <Icon name="left" size={22} tint={color.mint} />
          </Pressable>
        )}
        <Text style={[styles.title, !inside && styles.first]} numberOfLines={1}>
          {inside ? nameOf(shown!.folder) : "Files on the computer"}
        </Text>
        {waiting && ready && <ActivityIndicator color={color.mint} />}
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
      {props.trouble && (
        <Text style={styles.trouble} accessibilityLiveRegion="polite">
          {props.trouble}
        </Text>
      )}
      <FlatList
        // Another folder begins at its top.
        key={shown?.folder}
        data={shown?.entries ?? []}
        keyExtractor={(item, index) => `${index} ${item.n}`}
        contentContainerStyle={{ paddingBottom: props.insets.bottom + 16 }}
        ListEmptyComponent={<Text style={styles.empty}>{empty}</Text>}
        ListFooterComponent={
          shown?.more ? (
            <Pressable accessibilityRole="button" disabled={still} onPress={props.onMore} style={({ pressed }) => [styles.item, (pressed || still) && styles.pressed]}>
              <Text style={styles.more}>Show more</Text>
            </Pressable>
          ) : undefined
        }
        renderItem={({ item }) => {
          const folder = item.s === undefined;
          return (
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={folder ? `Open ${item.n}` : `Get ${item.n}`}
              disabled={still}
              onPress={() => {
                tick();
                if (!folder) props.onTake(shown!.folder, item);
                else if (item.p) props.onLook(item.p);
                else props.onLook(shown!.folder, item.n);
              }}
              style={({ pressed }) => [styles.item, pressed && styles.itemPressed]}
            >
              <Icon name={folder ? "files" : "file"} size={24} tint={folder ? color.mint : color.soft} />
              <Text style={styles.name} numberOfLines={2}>
                {item.n}
              </Text>
              {folder ? <Icon name="right" size={18} tint={color.soft} /> : <Text style={styles.size}>{size(item.s!)}</Text>}
            </Pressable>
          );
        }}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { ...StyleSheet.absoluteFill, gap: 12, paddingHorizontal: 14, backgroundColor: color.ground },
  top: { flexDirection: "row", alignItems: "center", gap: 10 },
  title: { flex: 1, color: color.text, fontSize: 22, fontWeight: "700" },
  first: { paddingLeft: 8 },
  round: { width: 40, height: 40, alignItems: "center", justifyContent: "center" },
  trouble: { padding: 14, borderRadius: 18, color: color.text, fontSize: 15, lineHeight: 21, backgroundColor: color.panel },
  item: { minHeight: 56, flexDirection: "row", alignItems: "center", gap: 14, paddingHorizontal: 12, borderRadius: 14 },
  itemPressed: { backgroundColor: color.panel },
  name: { flex: 1, color: color.text, fontSize: 17 },
  size: { color: color.soft, fontSize: 14, fontVariant: ["tabular-nums"] },
  more: { color: color.mint, fontSize: 16, fontWeight: "600" },
  empty: { padding: 12, color: color.soft, fontSize: 15 },
  pressed: { opacity: 0.6 },
});
