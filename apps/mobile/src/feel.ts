import { Platform, Vibration } from "react-native";

/** A short tick under the finger. iPhones only offer a long buzz here, so they stay still. */
export function tick(strong = false) {
  if (Platform.OS === "android") Vibration.vibrate(strong ? 18 : 8);
}
