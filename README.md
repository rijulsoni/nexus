# NEXUS

NEXUS connects your own computers and phone directly, without a server, an account or a cloud. See and use the screen of another Mac or Windows PC, share one keyboard and mouse between them, and send files, copied text, sound, camera and microphone.

**This is an early preview.** It has been used between one Mac and one Windows PC on the same Wi-Fi. Much of it has been tested only automatically or with sample data. The [state of each part](docs/compatibility.md) says which.

## What it does

| | |
| --- | --- |
| Use another computer | Its screen in a window, with sound, mouse and keyboard. A second window for a second display, screenshots, recording, a black screen for whoever is there. Or only watching, and asking for control later |
| One keyboard and mouse | The pointer goes over the edge of the screen to the other computer and back |
| Files | Send, browse, preview, search and fetch files and folders, also into a folder you choose. Make folders, rename, and move things to the Trash. A broken transfer goes on where it stopped |
| One folder on both | What changes in it on one computer changes on the other. Old versions stay |
| Messages | Write to whoever is at the other computer, or send a link to open there |
| Clipboard | Copied text, pictures and files, while it is on at both |
| Camera and microphone | On the other computer, and there as a webcam or microphone for other programs, with free extra software in some cases |
| Phone | Trackpad, keyboard, the computer’s screen, media, slides, photos and files |

The [guide](docs/guide.md) explains how to use all of it.

## Safety in short

- Two computers are paired once by comparing six digits on both screens. After that, only the paired certificates open a connection, over QUIC with TLS 1.3.
- Someone at the other computer presses **Allow** for control and for the screen, or **Only watch**, unless that computer was told to let this one in without asking.
- Control + Option + Esc, or Control + Alt + Esc on a PC, takes the keyboard and mouse back at any time.
- NEXUS has no telemetry and no server. It asks GitHub for new versions only if you turn that on. Nobody outside has reviewed its security. The [threat model](docs/threat-model.md) names what is open, and [SECURITY.md](SECURITY.md) how to report a problem.

## What it cannot do

- Unlock a computer, or keep a laptop going with its lid closed.
- Reach a computer in another network by itself. That takes a private network such as Tailscale.
- Control a Linux computer or show its screen. The CLI and the shared parts build there.
- Install without a warning. Neither the Windows installer nor the Mac app is signed with a paid certificate.

## Build the desktop app

NEXUS needs macOS 13 or later, or Windows 10 or 11. To build it, install [Rust](https://rustup.rs) and [Node.js](https://nodejs.org) 24, and on a Mac the Xcode Command Line Tools. The app is made with Tauri 2, React and TypeScript.

```sh
cd apps/desktop
npm ci
npm run tauri dev                        # run with live reload
npm run tauri build -- --bundles app     # build NEXUS.app
# macOS forgets permissions when an unsigned app changes. With a code-signing certificate:
# APPLE_SIGNING_IDENTITY="<certificate name>" npm run tauri build -- --bundles app
```

`npm run dev` alone opens the interface in a browser at `http://localhost:5173` with sample data. Production builds leave that data out. When NEXUS starts, it accepts connections and connects again if it did so when it was last used. **Disconnect** ends that. Pairing uses UDP port 49049 and connections use UDP port 49048.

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

`apps/mobile` is an Expo (React Native) app that turns a phone into a trackpad and keyboard for the computer, shows the computer’s screen to touch, types live, controls media playback and volume, works as an air mouse, turns slides, opens apps, locks, sleeps or restarts the computer, copies text both ways, sends photos and files to the computer’s Downloads folder, and shows and searches the computer’s folders to get files and whole folders from. The phone and the computer must be on the same network.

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

The trackpad understands: slide, tap, two-finger tap for right-click, two-finger scroll with a glide, pinch to zoom, three- or four-finger swipes for desktops and open windows, and tap-then-hold to drag. Many Android phones take a screenshot on three fingers, so **Windows** below the trackpad does the same: tap it for all windows, slide it for desktops. Pinch and swipes send the matching keyboard shortcuts.

**Screen** shows the main display in place of the trackpad: tap to click, hold to right-click, hold and slide to drag, slide to scroll (or to move around when zoomed in), pinch to zoom. The arrows turn it sideways over the whole phone. There, **Fill the phone** stretches it over the black sides, and the same button gives it its true shape again. A Mac asks for **Screen & System Audio Recording** the first time. With several displays, **Next display** goes through them. **Hear the computer** plays its sound on the phone, which is off at first because a phone next to the computer would play everything a second time. The phone needs a current Android System WebView, or iOS 16.4.

`npm test` runs the phone's link code against the real Rust service with a recorder in place of the pointer and keyboard. The app has been tested in a browser and bundles for Android and iOS. It has been used on an Android phone with Expo Go. Receiving a file from a Mac has crashed there once, and the cause is not known.

## Development

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

The [contribution notes](CONTRIBUTING.md) explain the layout and the checks. Further reading: [state of each part](docs/compatibility.md), [protocol](docs/protocol.md), [threat model](docs/threat-model.md), [command line](docs/cli.md) and the [original plan](docs/MASTER_PLAN.md).

## License

[Mozilla Public License 2.0](LICENSE). The programs of others inside the app are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
