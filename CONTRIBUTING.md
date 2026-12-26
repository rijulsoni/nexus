# Contributing

The most useful help now is trying NEXUS between two real computers. The [state of each part](docs/compatibility.md) shows what nobody has confirmed. Reports from people who tried something are as welcome as code.

## Layout

| Folder | What it is |
| --- | --- |
| `crates/nexus-control` | The rules of control, without network or system |
| `crates/nexus-core` | Settings, received files, pace of the video, noise reduction |
| `crates/nexus-transport` | Pairing, sessions and everything sent over them |
| `crates/nexus-platform` | What differs between macOS and Windows |
| `crates/nexus-webcam` | The library that Windows 11 loads as a camera |
| `crates/nexus-phone` | The computer’s side of the phone link |
| `apps/desktop` | The app: React in `src`, Rust in `src-tauri`, which is a workspace of its own |
| `apps/mobile` | The phone app |
| `apps/cli` | The command line, for diagnostics |

## Checks

GitHub runs these on macOS, Windows and Linux.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace

cd apps/desktop && npm ci && npm run build
cd src-tauri && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked

cd apps/mobile && npm ci && npm run check && npm test
```

`npm run dev` in `apps/desktop` shows the interface in a browser with sample data. On Windows, run `npm run webcam` in `apps/desktop` before the checks of `src-tauri`.

## Please

- Keep a change to one thing, and add a test for what it fixes.
- Never let a test post real input, turn on a camera or microphone, or lock a computer unasked.
- A change to what is sent between computers needs a new `VERSION` in `crates/nexus-transport/src/control.rs`, or must be ignored by older versions.
- Anything that lets the other computer do more belongs in the [threat model](docs/threat-model.md).
- After changing dependencies of the desktop app, run `python3 scripts/notices.py`.
- Say what you tried on real computers and what you did not.

What you contribute is under the [Mozilla Public License 2.0](LICENSE), like the rest.

## Making a release

Set the version in `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/src-tauri/Cargo.toml` and `apps/desktop/package.json`. Push a tag such as `v0.1.0`. GitHub then builds the installer for Windows and the app for Macs with Apple chips, and puts both with their checksums into a draft that only maintainers see. Try both, then publish the draft.
