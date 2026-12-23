// Builds the library that Windows loads for the webcam, for the installer to take along.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform === "win32") {
  const tauri = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri");
  const target = join(tauri, "target", "webcam");
  execFileSync("cargo", ["build", "--locked", "--release", "-p", "nexus-webcam", "--target-dir", target], {
    cwd: join(tauri, "..", "..", ".."),
    stdio: "inherit",
    // The service of Windows must find everything in the library itself.
    env: { ...process.env, RUSTFLAGS: "-C target-feature=+crt-static" },
  });
  mkdirSync(join(tauri, "webcam"), { recursive: true });
  copyFileSync(join(target, "release", "nexus_webcam.dll"), join(tauri, "webcam", "nexus_webcam.dll"));
}
