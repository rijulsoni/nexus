import { Component, type ReactNode } from "react";
import { ScrollView, StyleSheet, Text, View } from "react-native";
import { lastStep } from "./steps";
import { Button, color } from "./theme";

type Handler = (error: unknown, fatal?: boolean) => void;
/** React Native's own. A browser has none. */
const errors = (globalThis as { ErrorUtils?: { getGlobalHandler: () => Handler; setGlobalHandler: (handler: Handler) => void } })
  .ErrorUtils;

/** Says what went wrong instead of ending the app, so that whoever sees it can pass it on. */
export class Trouble extends Component<{ children: ReactNode }, { reason?: string }> {
  state: { reason?: string } = {};
  private before?: Handler;

  static getDerivedStateFromError(error: unknown) {
    return { reason: tell(error) };
  }
  componentDidMount() {
    this.before = errors?.getGlobalHandler();
    // Errors outside of drawing, which would otherwise end the app.
    errors?.setGlobalHandler((error, fatal) => {
      if (!fatal) return this.before?.(error, fatal);
      const reason = tell(error);
      console.log(`[trouble] ${reason}`);
      this.setState({ reason });
    });
  }
  componentWillUnmount() {
    if (this.before) errors?.setGlobalHandler(this.before);
  }

  render() {
    const { reason } = this.state;
    if (reason === undefined) return this.props.children;
    return (
      <View style={styles.screen}>
        <Text style={styles.title} accessibilityRole="header">
          Something went wrong
        </Text>
        <Text style={styles.body}>
          Take a screenshot of this page for whoever helps you. Then start again and scan the code on the computer.
        </Text>
        <ScrollView style={styles.box}>
          <Text style={styles.reason} selectable>
            {reason}
          </Text>
        </ScrollView>
        <Button primary label="Start again" onPress={() => this.setState({ reason: undefined })} />
      </View>
    );
  }
}

function tell(error: unknown): string {
  const what = error instanceof Error ? `${error.name}: ${error.message}\n\n${error.stack ?? ""}` : String(error);
  const step = lastStep();
  return `${step ? `Last step with a file: ${step}\n\n` : ""}${what}`.slice(0, 3000);
}

const styles = StyleSheet.create({
  screen: { flex: 1, gap: 16, paddingHorizontal: 24, paddingTop: 72, paddingBottom: 40, backgroundColor: color.ground },
  title: { color: color.text, fontSize: 26, fontWeight: "700" },
  body: { color: color.soft, fontSize: 16, lineHeight: 23 },
  box: { flex: 1, padding: 14, borderRadius: 14, backgroundColor: color.panel },
  reason: { color: color.text, fontSize: 13, lineHeight: 19 },
});
