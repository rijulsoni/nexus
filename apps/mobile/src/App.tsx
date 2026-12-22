import { StatusBar } from "expo-status-bar";
import { useState } from "react";
import { SafeAreaProvider } from "react-native-safe-area-context";
import { Control } from "./Control";
import { parseCode, type Target } from "./link";
import { Start } from "./Start";

export function App() {
  // Kept in memory only, like the secret on the computer.
  const [target, setTarget] = useState<Target>();
  const [notice, setNotice] = useState<string>();

  function code(text: string): boolean {
    const next = parseCode(text);
    if (!next) return false;
    setNotice(undefined);
    setTarget(next);
    return true;
  }

  return (
    <SafeAreaProvider>
      <StatusBar style="light" />
      {target ? (
        <Control
          target={target}
          onLeave={(reason) => {
            setNotice(reason);
            setTarget(undefined);
          }}
        />
      ) : (
        <Start notice={notice} onCode={code} />
      )}
    </SafeAreaProvider>
  );
}
