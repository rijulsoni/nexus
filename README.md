# NEXUS

NEXUS aims to let two nearby computers share a keyboard, mouse and text clipboard over a local network. The first milestone is a local feasibility check. This build includes diagnostics and a local macOS input experiment. LAN discovery and authenticated sessions are implemented. Sharing a keyboard and mouse between computers is [in progress](docs/phase-2.md): the app can ask for control of another computer, but this has not run between two real computers yet.

## Desktop app

NEXUS stays in the menu bar when its window is closed. The icon there names who is in control, stops it, and quits NEXUS.

The dashboard in `apps/desktop` (Tauri 2, React, TypeScript) finds nearby computers, pairs with them, keeps them connected and removes trust. On a connected computer, **Control** uses this keyboard and mouse there once someone presses **Allow** on it. The pointer comes back over the edge between the two and can go there again, until control ends. Control + Option + Esc ends it, or Control + Alt + Esc on a PC. While the pointer is on a computer that is being used, an island at the top of its screen names who is using it; it opens for a moment when the pointer arrives, then becomes small by itself. On the computer in control, the edge the pointer went over lights up. **View screen** shows the screen of a connected Mac or PC, plays its sound and uses it from there ([in progress](docs/phase-3.md)). **Hide it there** under **More** in it turns that computer’s own displays black and holds back its keyboard and mouse, if it may be used without asking. Control + Option + Esc there, or Control + Alt + Esc on a PC, locks it and ends the use. **Press there** has shortcuts that this computer would take itself. Files and folders dropped on the picture go to that computer. **Auto**, **Sharp** and **Data saver** there choose between speed, clear text and little data. Under **More** in it are also **Take a screenshot** and **Record the screen**, which saves the picture, the pointer and the sound as a video. Both go to Downloads on the computer that looks. **Extra display** in it gives a Mac, or a PC with the free Virtual Display Driver, one more display that is shown on the computer that looks ([Phase 4](docs/phase-4.md)). **Camera or mic** shows a camera of this Mac or PC on the connected computer, or lets it hear the microphone. On Windows 11, and on a Mac with OBS installed, **Use as webcam** offers the camera to other programs there, and **Use as microphone** does the same for the microphone on a computer with a virtual cable ([Phase 5](docs/phase-5.md)). **Files** offers files to a connected computer, which saves them in Downloads once someone there accepts. It also shows the folders of that computer and gets files from them, if this one may use it without asking. Files and folders can also be dropped on the window. **Share clipboard** passes copied text, pictures and files up to 100 MB between connected computers while it is on at both; it is off at every launch. It uses the same Rust crates, identity and trust store as the CLI. Node.js is needed to build it. The details of a connected computer have **Lock**, **Sleep** and **Restart** for it, if it may be used without asking. After any of them someone has to be at that computer: NEXUS cannot unlock, wake or log in from elsewhere, and a Mac with FileVault is not even on the network until its password is typed.

```sh
cd apps/desktop
npm ci
npm run tauri dev                        # run with live reload
npm run tauri build -- --bundles app     # build NEXUS.app
# macOS forgets permissions when an unsigned app changes. With a code-signing certificate:
# APPLE_SIGNING_IDENTITY="<certificate name>" npm run tauri build -- --bundles app
```

`npm run dev` alone opens the interface in a browser at `http://localhost:5173` with sample data. Production builds leave that data out. When NEXUS starts, it accepts connections and connects again if it did so when it was last used. **Disconnect** ends that. Pairing uses UDP port 49049 and connections use UDP port 49048. The app needs macOS 13 or later and also runs on Windows.

### Windows

GitHub builds an installer after every change to the app: open **Actions**, **Windows app**, the newest run, and download **NEXUS-Windows** at the bottom. This needs a GitHub login. The installer is not signed, so Windows warns about it. Quit NEXUS in the tray before installing a newer one.

To build it yourself, install [Rust](https://rustup.rs), [Node.js](https://nodejs.org) and the Visual Studio Build Tools with **Desktop development with C++**. Then, in Command Prompt:

```bat
cd apps\desktop
npm ci
npx tauri build --no-bundle
src-tauri\target\release\nexus-desktop.exe
```

If Windows Firewall asks, allow access on private networks only.

## Phone app

`apps/mobile` is an Expo (React Native) app that turns a phone into a trackpad and keyboard for the computer, shows the computer’s screen to touch, types live, controls media playback and volume, works as an air mouse, turns slides, opens apps, locks, sleeps or restarts the computer, copies text both ways, sends photos and files to the computer’s Downloads folder, and receives files from the computer. The phone and the computer must be on the same network.

1. Install **Expo Go** on the phone from the App Store or Play Store.
2. On the computer:

   ```sh
   cd apps/mobile
   npm ci
   npm start
   ```

3. Scan the terminal's QR code with Expo Go (Android) or the Camera app (iPhone). The NEXUS phone app opens.
4. In NEXUS on the computer, choose **Phone**, then **Connect a phone**. The first time, NEXUS shows which macOS permission to give: **System & App Protection Override** with **Override System Protections** on macOS 27.3 or later, **Accessibility** before that.
5. In the phone app, tap **Scan code** and point it at the code in NEXUS.

The trackpad understands: slide, tap, two-finger tap for right-click, two-finger scroll with a glide, pinch to zoom, three- or four-finger swipes (also on the slider below the trackpad, because many Android phones take a screenshot on three fingers) for desktops and open windows, and tap-then-hold to drag. Pinch and swipes send the matching keyboard shortcuts.

**More**, then **Computer screen** shows the main display in place of the trackpad: tap to click, hold to right-click, hold and slide to drag, slide to scroll (or to move around when zoomed in), pinch to zoom. The arrows turn it sideways over the whole phone. There, **Fill the phone** stretches it over the black sides, and the same button gives it its true shape again. A Mac asks for **Screen & System Audio Recording** the first time. There is no sound on the phone, and only the main display is shown. The phone needs a current Android System WebView, or iOS 16.4.

`npm test` runs the phone's link code against the real Rust service with a recorder in place of the pointer and keyboard. The app has been tested in a browser and bundles for Android and iOS. It has not been run on a physical phone yet.

## Try the diagnostic

With stable Rust and a native linker installed, run from the repository root.

```sh
cargo run --locked -- doctor
```

On macOS 10.15 or later, the process checks three CoreGraphics permissions without requesting access. A missing grant is a valid result. Running from a different terminal or a packaged app may yield different permissions. Windows and Linux report permissions as unchecked. Linux also reports the session type when available.

## Test the Phase 1 handshake

```sh
cargo run --locked -- loopback
```

Two endpoints inside one process bind ephemeral ports on 127.0.0.1. Each trusts the other’s temporary certificate for this run. After a mutual TLS handshake over QUIC, the endpoints exchange a versioned Hello and 100 sequential pings. The reported median and p95 measure application round trips on one machine. There is no saved identity or pairing step.

See the [diagnostic protocol](docs/protocol.md) for the wire format and validation rules.

## Create a device identity

```sh
cargo run --locked -- identity init
cargo run --locked -- identity show
```

`init` stores a certificate and private key in this user's macOS Keychain or Windows Credential Manager. Repeating it reads the existing identity. `show` prints the certificate's SHA-256 fingerprint. Linux currently returns an unsupported error. The saved identity is used by authenticated diagnostic sessions. `loopback` still uses temporary identities.

## Discover nearby endpoints

In one terminal, run `cargo run --locked -- listen "My Mac"`. In another, run `cargo run --locked -- discover`. The listing is explicitly untrusted. If multicast is blocked, use `cargo run --locked -- probe <host:port>` with the UDP port printed by `listen`. A successful response confirms only that a Nexus discovery process answered. It does not establish identity or a session.

Set a local display name with `cargo run --locked -- config set-name "My Mac"` and read it with `cargo run --locked -- config show`. Configuration is saved with a temporary file and atomic replacement.

## Authenticated diagnostic session on two Macs

Each Mac runs `nexus identity init` and `nexus identity export <file>`. Exchange the public `.der` files. On each Mac, compare the other Mac’s full SHA-256 fingerprint through an independent channel, then run `nexus trust add <peer-file> <fingerprint>`. Both people must do this. Copying a certificate file without checking its fingerprint is insufficient.

On the receiving Mac, run `nexus session listen 49048`. On the other Mac, run `nexus session ping <host:49048> <server-fingerprint>`. The session exchanges a Hello and 100 diagnostic pings. `nexus trust list` shows imported peers. `nexus trust revoke <fingerprint>` removes one and prevents further diagnostic requests, including on a listener that is already running. A listener needs a restart to recognize a newly added peer.

To skip the file transfer, run `nexus pair listen 49049 <their-fingerprint>` on one Mac and `nexus pair connect <host:49049> <their-fingerprint>` on the other, then type `APPROVE` on both. Unanswered prompts expire after 110 seconds. Pairing runs over mutual TLS, and each Mac accepts only the device whose fingerprint was entered, so nobody else on the network can approve in its place.

`nexus session watch <host:49048> <fingerprint>` opens a session and keeps it open. It sends a heartbeat every second. After a lost connection it retries with growing delays, from 1 to about 10 seconds, and looks the address up again each time. It stops for good when either side removes trust. Sessions carry heartbeats only, and reconnecting never restores remote control. Automated tests cover this on one machine; no two-Mac test has run yet.

## Try HyperShare Input Lab on macOS

With Apple Command Line Tools installed, run `./scripts/input-lab`. Select **Start test**, move the pointer over the grid and try a left click. Hold a letter key to see one press despite auto-repeat. Press Escape or switch apps while holding the key. The held count should drop to zero and stay there until a fresh start.

The lab handles events in its own window. It does not monitor other apps or save typed text. Modifiers, system shortcuts and right clicks are outside this experiment.

Run `./scripts/input-lab --self-test` to exercise the handlers in a hidden AppKit window. The test simulates focus, sends key events to that window, invokes mouse handlers directly and posts a focus-loss notification. It does not verify physical input or OS-level injection.

## Roadmap

[Phase 1 build plan](docs/phase-1.md) covers LAN discovery, pairing and the two-computer acceptance test.

## Development

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

See the [test matrix and backlog](docs/compatibility.md), [platform boundary](docs/adr/0001-platform.md), [threat model](docs/threat-model.md) and [original proposal](docs/MASTER_PLAN.md). The proposal describes future work. The license decision is pending.
