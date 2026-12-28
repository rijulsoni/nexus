# The command line and diagnostics

The CLI in `apps/cli` tests the network part without the app. It uses the same identity and trusted computers.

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

See the [diagnostic protocol](protocol.md) for the wire format and validation rules.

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

To skip the file transfer, run `nexus pair listen 49049` on one Mac and `nexus pair connect <host:49049>` on the other. Both show a number with six digits. If it is the same on both, type `APPROVE` on both. Unanswered prompts expire after 110 seconds. Pairing runs over mutual TLS, and the number depends on the certificates of both, so somebody in between cannot make the same one appear.

`nexus session watch <host:49048> <fingerprint>` opens a session and keeps it open. It sends a heartbeat every second. After a lost connection it retries with growing delays, from 1 to about 10 seconds, and looks the address up again each time. It stops for good when either side removes trust. Sessions carry heartbeats only, and reconnecting never restores remote control. Automated tests cover this on one machine; no two-Mac test has run yet.

## Try HyperShare Input Lab on macOS

With Apple Command Line Tools installed, run `./scripts/input-lab`. Select **Start test**, move the pointer over the grid and try a left click. Hold a letter key to see one press despite auto-repeat. Press Escape or switch apps while holding the key. The held count should drop to zero and stay there until a fresh start.

The lab handles events in its own window. It does not monitor other apps or save typed text. Modifiers, system shortcuts and right clicks are outside this experiment.

Run `./scripts/input-lab --self-test` to exercise the handlers in a hidden AppKit window. The test simulates focus, sends key events to that window, invokes mouse handlers directly and posts a focus-loss notification. It does not verify physical input or OS-level injection.
