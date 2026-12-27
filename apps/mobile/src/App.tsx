import { StatusBar } from "expo-status-bar";
import { useEffect, useState } from "react";
import { SafeAreaProvider } from "react-native-safe-area-context";
import { Control } from "./Control";
import { parseCode, type Target } from "./link";
import { turn } from "./Screen";
import { Start } from "./Start";
import { Trouble } from "./Trouble";

export function App() {
  return (
    <Trouble>
      <Pages />
    </Trouble>
  );
}

function Pages() {
  // Kept in memory only, like the secret on the computer.
  const [target, setTarget] = useState<Target>();
  const [notice, setNotice] = useState<string>();

  // Only the computer's screen is ever shown sideways.
  useEffect(() => turn(false), []);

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
