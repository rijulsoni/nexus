import { useImperativeHandle, useRef, type Ref } from "react";
import { StyleSheet } from "react-native";
import { WebView } from "react-native-webview";
import { PAGE } from "./page";

export type ViewerHandle = { post: (text: string) => void };

/** Only pages from a safe address may decode video. Nothing is loaded from it. */
const SOURCE = { html: PAGE, baseUrl: "https://localhost/" };

export function Viewer(props: { ref?: Ref<ViewerHandle>; onSaid: (text: string) => void }) {
  const web = useRef<WebView<{}>>(null);
  useImperativeHandle(props.ref, () => ({ post: (text) => web.current?.postMessage(text) }), []);
  return (
    <WebView<{}>
      ref={web}
      source={SOURCE}
      originWhitelist={["https://localhost"]}
      onMessage={(event) => props.onSaid(event.nativeEvent.data)}
      scrollEnabled={false}
      bounces={false}
      overScrollMode="never"
      setSupportMultipleWindows={false}
      // The button for sound is not in the page.
      mediaPlaybackRequiresUserAction={false}
      allowFileAccess={false}
      textInteractionEnabled={false}
      webviewDebuggingEnabled={__DEV__}
      style={styles.web}
    />
  );
}

const styles = StyleSheet.create({ web: { flex: 1, backgroundColor: "#0a1015" } });
