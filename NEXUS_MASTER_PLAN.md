# NEXUS — Master Engineering & Development Plan

> One workspace. Every device.
>
> A free, open-source, local-first workspace connectivity platform combining **HyperShare** (keyboard/mouse sharing), **GhostDisplay** (screen mirroring / extended displays), and **StreamForge** (virtual camera / microphone / audio-video processing).

**Plan revision:** 2.0 · 22 December 2026  
**Status:** Proposed engineering specification — implementation and benchmarks not started.  
**Working assumption:** One primary developer, Rust-first, Windows/macOS/Linux, desktop-to-desktop first.  
**Language:** English technical specification with Hinglish implementation guidance.  
**Name:** Nexus is provisional; check trademark, package names and repository availability before launch.

---

## 0. How to use this plan

This file is the project's source of truth. Keep it in the repository as `docs/MASTER_PLAN.md`. Read sections 1–8 before writing feature code; then execute section 9 in order. Do not tick a task merely because code exists: use its acceptance criteria, test evidence, and platform support matrix. Update architecture decision records (ADRs) when choices change.

**Sabse important:** Pehle native platform feasibility prove karo, phir secure connectivity, phir input sharing, phir video, phir virtual devices. Polished UI aur extra features baad mein.

### First three milestones

| Milestone | What must actually work |
|---|---|
| M0 — Feasibility | Demonstrate capture, native input, hardware encode/decode and virtual-device risks on representative OSes. |
| M1 — Nexus Core | Two devices discover, pair, authenticate, connect, measure latency and revoke trust on a LAN. |
| M2 — First useful release | Keyboard/mouse sharing and text clipboard on verified OS combinations, with safe disconnect and real benchmarks. |

The project is not considered complete until all three modules are usable on their **documented** supported configurations. Do not advertise universal compatibility without testing.

## 1. Product definition

### 1.1 Primary users and real workflows

1. Developer with Windows desktop and Mac/Linux laptop: move cursor to another computer and type without switching peripherals.
2. Student with an unused laptop: use it as a second screen for another computer.
3. Creator/remote worker: use a camera source and enhanced microphone as selectable devices in video-conferencing or recording apps.
4. Privacy-conscious user: pair devices locally without uploading screen, microphone or clipboard content to a cloud.

### 1.2 Modules and release scope

| Module | MVP capability | Later capability |
|---|---|---|
| Nexus Core | Discovery, pairing, identity, session authentication, permissions, reconnect, status | Multi-device session policies, optional internet connectivity |
| HyperShare / Control | Edge switching, keyboard, mouse, text clipboard | Layout profiles, drag/drop, file clipboard, accessibility support |
| GhostDisplay / Display | Mirror one source to a native viewer at 1080p60 target | True extended monitor, multiple monitors, 4K/high refresh, connected touch |
| StreamForge / Studio | Local camera preview, audio pass-through, one virtual-camera path | Denoising, AEC, virtual microphone, background effects, remote camera |
| Transfer (supporting feature) | After core: explicit file send/accept | Resume, folder transfer, drag/drop |
| Remote (future) | Not part of initial release | Authorized remote desktop over internet, optional relay |
| Mobile (future) | Not part of initial release | Android/iOS camera/display clients |

### 1.3 Explicit non-goals for initial release

- Zero latency: physical capture, encoding, transmission, decoder and display all add time.
- Mandatory account, cloud service, telemetry or subscription.
- Internet remote control, silent/unattended access, lock screen or secure desktop bypass.
- Custom encryption, custom codec, new kernel driver when a supported user-mode route exists.
- A proprietary competitor's interface reproduced pixel-for-pixel.
- AI features without a measurable quality or usefulness benefit.
- Supporting every Linux compositor or every OS version from day one.

### 1.4 UX requirements

One app installed on each computer. The user discovers devices, explicitly pairs, arranges the device topology, chooses a feature and starts/stops a session. A tray/menu-bar indicator identifies active sharing. Device cards show connection, supported features and permission requirements; do not show fake latency or GPU information. Keep modes distinct so a keyboard event is not both forwarded via HyperShare and injected by a display-control session.

Suggested navigation: Overview → Devices → Control → Display → Studio → Diagnostics → Settings. Visual arrangement is useful for Control, but the actual engine and session state remain in Rust.

## 2. Architecture decisions (ADRs)

| ADR | Proposed decision | Rationale / re-evaluate if |
|---|---|---|
| 001 | Modular monolith, Rust core, same app on each endpoint | Avoid service and deployment overhead; isolate a worker only for measured stability/security reasons. |
| 002 | Tauri 2 dashboard; native media viewer | WebView adequate for settings, not the hot GPU/frame path. |
| 003 | QUIC for commands, input, data; WebRTC for audio/video | Different reliability and timing needs; avoids writing a custom media transport. |
| 004 | GStreamer with Rust bindings for first media implementation | Mature media graph and platform codec options; test packaging, latency and surface interop before locking. |
| 005 | Native platform adapters with narrowly scoped FFI | OS APIs/driver models differ. Rust does not eliminate Windows C++/WDK or macOS Swift requirements. |
| 006 | LAN-first, discovery not trusted, paired identities | Private, no server dependency, distinguish discovery from authentication. |
| 007 | Versioned protobuf envelope + typed state machines | Explicit contract, bounded parsing, compatibility and testing. |
| 008 | Config files + OS credential store | No database until queryable historical data or migration complexity justifies one. |
| 009 | Optional native extensions installed with explicit user permission | Control/mirror should not depend on signing or installation of all other modules. |
| 010 | No 100% Rust purity requirement, no plugin framework initially | Minimize complexity; static module interfaces first. |
| 011 | Capability negotiation per endpoint | Feature parity across operating systems cannot be assumed. |
| 012 | Provisional MPL-2.0 for original code | Final license depends on reused code, native SDK, codec, model weights and distribution audit. |

Record each ADR under `docs/adr/NNNN-title.md` with context, alternatives, chosen decision, evidence/reversal triggers, and date. Mark uncertain choices as proposed until validated.

## 3. High-level system architecture

```mermaid
flowchart TD
    UI["Tauri dashboard / tray"] --> IPC["Typed local commands + state events"]
    CLI["Developer CLI"] --> CORE["Nexus Core / session supervisor"]
    IPC --> CORE
    CORE --> AUTH["Device registry + trust + permissions"]
    CORE --> CTRL["Input / clipboard engine"]
    CORE --> MEDIA["Native media engine"]
    CORE --> XFER["File transfer"]
    CTRL --> PLATFORM["Platform adapters"]
    MEDIA --> PLATFORM
    CTRL --> QUIC["QUIC transport"]
    XFER --> QUIC
    AUTH --> QUIC
    MEDIA --> RTC["WebRTC media transport"]
    QUIC <--> PEER["Paired peer"]
    RTC <--> PEER
    PLATFORM --> WIN["Windows APIs + optional drivers"]
    PLATFORM --> MAC["macOS APIs + extensions"]
    PLATFORM --> LINUX["Linux portals, PipeWire, X11"]
```

### 3.1 Deployment and process model

- **nexus-desktop:** Tauri process, dashboard commands, tray and session supervisor. Rust core is a library in this process for MVP.
- **nexus-cli:** Headless development/test executable linked to that same core; does not duplicate protocol or permissions. Start only within an interactive user session for native input tests.
- **Native display viewer:** Dedicated native rendering surface/window; media graph remains Rust/GStreamer managed. Never serialize frames to JavaScript.
- **Optional extensions:** OS virtual display/camera/audio components. Use OS-required processes and authenticated, narrowly scoped local interfaces. A separate media worker is a later optimization only if crash isolation or performance measurements justify it.
- No TCP/HTTP localhost admin API by default; UI invokes explicit commands, and native IPC uses OS access control.
- Closing the dashboard window can keep an explicitly enabled tray session running; quitting the app shuts down capture, input and native resources. No hidden automatic startup by default.

### 3.2 Concurrency

| Worker / execution context | Responsibility | Rule |
|---|---|---|
| Main UI event loop | Windows, tray, permission dialogs | Never block on network or heavy processing. |
| Tokio runtime | QUIC, session tasks, discovery, timers | No capture/codec work on async executor threads. |
| Input backend thread | Receive OS events, enforce active ownership | Minimal hot path; bounded queues and event ordering. |
| Media pipeline threads | Capture, encode, transmit, decode, present | GPU-backed buffers, bounded buffering. |
| Audio callback | Read/write device blocks | No blocking I/O, heavy allocations, locks or logging in callback. |
| Background worker | File hashing, transfer I/O, diagnostics | Limit bandwidth and resource use to protect interactive flows. |

Use cancellation tokens, task supervision and explicit start/stop ownership. Session teardown releases keys and buttons, stops capture and revokes leases. Queue capacity/limits must be explicit and observable.

### 3.3 Platform interfaces

Define testable traits (illustrative, not final Rust signatures): `InputCapture`, `InputInjector`, `ScreenCapture`, `VirtualDisplayProvider`, `CameraSource`, `VirtualCameraSink`, `AudioSource`, `VirtualAudioSink`, `CredentialStore`, `CapabilityProbe`.

- Capture sources yield timestamps plus typed native surface handles or owned CPU fallback frames.
- Encoders and renderers advertise supported pixel formats and GPU interop; fall back cleanly to an explicit CPU path.
- Native APIs and unsafe FFI stay inside platform/driver crates, with documented ownership and lifetime contracts.
- Core owns feature and session policy; platform layer must not independently accept network commands.
- Unsupported features return actionable errors and a capability flag, not a silent no-op.

## 4. Technology stack and dependency policy

| Layer | Technology | Status |
|---|---|---|
| Language/toolchain | Rust stable, edition 2024, Cargo workspace | Baseline; choose and pin supported stable toolchain after environment test |
| UI | Tauri 2, React, TypeScript, Vite | Selected for dashboard; no media frames through IPC |
| State and UI data | Zustand or minimal React state | Optional; add only if needed |
| Async | Tokio, tokio-util | Selected |
| Networking | Quinn + rustls | Selected for LAN control/data |
| Discovery | mdns-sd, manual direct address fallback | Selected; discovery is untrusted |
| Protocol | prost / protobuf; length-delimited reliable messages | Selected; explicit bounded decoding |
| Data and config | serde, TOML, atomic config writes | Selected |
| Identity persistence | OS keychain/credential store; vetted Rust adapter | Validate backend and certificate handling |
| Certificate utilities | rcgen or equivalent | Candidate; never bypass verification |
| Media pipeline | gstreamer, gstreamer-video, gstreamer-app, gstreamer-webrtc | Selected for spike; pin compatible native runtime version |
| Media protocol | WebRTC (DTLS-SRTP, ICE, RTP/RTCP) via GStreamer | Selected for spike |
| Video codecs | Hardware H.264 where available and distribution permits; VP8/VP9 fallback candidate; AV1 later | Negotiate support, test decode/render; license audit |
| Rendering | Native GStreamer video sink / supported native GPU window; wgpu optional | Pick one based on zero-copy tests; do not force readback |
| Audio | GStreamer for streaming; CPAL / native APIs for Studio local I/O | Evaluate against actual devices |
| Audio codec | Opus | Selected for network audio |
| Audio enhancement | RNNoise first; DeepFilterNet later | Compare latency, quality and model licensing |
| AI video effects | ONNX Runtime or alternative native inference runtime | Deferred; do not include in MVP dependency tree |
| Native Windows | windows-rs, C++/WDK for driver where needed | Required by feature |
| Native macOS | Objective-C/Swift bridge, Apple native frameworks | Required by feature |
| Native Linux | ashpd/zbus, PipeWire bindings, libei/libportal, x11rb | Validate versions/backends; no root requirement for ordinary sessions |
| Errors/logging | thiserror, anyhow at binary boundary, tracing | Selected |
| File integrity | blake3 | Use only when Transfer is added |
| Testing | cargo test / nextest, proptest, cargo-fuzz, Criterion | Selected; fuzz/proptest where inputs justify it |
| Supply chain | cargo-deny, cargo-audit, SBOM, lockfiles | Selected |
| CI/CD | GitHub Actions, native OS runners | Signing secrets only in protected release workflow |

Do not pin random version numbers from a chat. Resolve compatible stable versions, commit `Cargo.lock`, frontend lockfile, `rust-toolchain.toml`, and document the tested GStreamer runtime/plugin set. Review transitive dependencies and feature flags. Do not bundle every GStreamer plugin. Test the installed application on a clean machine without development tools.

### Important packaging/licensing choice

GStreamer is LGPL and plugin/codec dependencies need their own review. Check the licenses for hardware SDKs, codecs, optional models and redistributed runtime files. Avoid copying code from copyleft projects into a differently licensed project without compatibility analysis. A free app can still incur signing and patent/licensing costs; do not promise them away. MPL-2.0 is a proposal, not final legal determination.

## 5. Networking, trust and protocol

### 5.1 LAN discovery and pairing

1. Each device advertises a minimal mDNS service (proposed `_nexus._udp.local.`) with supported protocol version and non-sensitive capability summary.
2. UI lists untrusted discovered peers; also allow manual address if multicast is blocked.
3. Initiate a limited pairing session. Authenticate peer identities using an out-of-band verified fingerprint (e.g. scan a QR code from the other screen or compare an adequately strong displayed fingerprint). Validate expected fingerprint and key possession; do not accept arbitrary TLS certificates for normal sessions.
4. Both endpoints explicitly approve pairing. Persist only verified peer identity and chosen grants, and store local private key in OS credential storage.
5. Future sessions establish authenticated QUIC/TLS and verify the pinned peer identity before any privileged operation.
6. Derive session-specific permissions, announce feature capabilities, then request explicit feature start.
7. Revocation removes the peer's trust record and immediately closes its active sessions.

Pairing proof and certificate verification need a separate security ADR and review before shipping. Never invent a new encryption primitive or rely solely on the friendly name, IP address, mDNS record, unchecked first connection or short unauthenticated PIN. If credential storage is unavailable, fail safely or use explicitly temporary identity; never silently write plaintext private keys.

### 5.2 Traffic lanes

| Lane | Reliability | Payload | Behavior |
|---|---|---|---|
| Session control | Reliable, ordered QUIC stream | Hello, permissions, session lifecycle, protocol errors | Dedicated bounded channel |
| Input transitions | Reliable, ordered QUIC stream | Key down/up, buttons, focus handoff, state barrier | Highest interactive priority |
| Pointer motion | QUIC datagrams | Sequence + cumulative/absolute movement state | Coalesce; reject stale epochs; reconcile loss |
| Clipboard | Reliable separate QUIC stream | Explicit typed text data | Consent, size limits, deduplication |
| File transfer | Reliable separate QUIC streams | Offer/accept/chunks/hash | Throttle to protect media and input |
| Media signaling | Authenticated QUIC control messages | SDP, ICE candidates, media fingerprint | Bound to authenticated peer/session |
| Video and audio | WebRTC | Encoded video, Opus audio | Tune network congestion/jitter buffers |
| Health | Control messages and transport stats | RTT, quality, loss, queue depth | No sensitive clipboard/input content |

QUIC streams share congestion control and physical network; separate streams alone are not sufficient priority isolation. Rate-limit bulk data, bound buffers, and measure p95 input delay while transferring files/streaming. Limit media bitrate/number of streams. QUIC datagrams must fit negotiated packet sizes and may be lost/reordered.

### 5.3 Protocol design outline (v1 draft)

Use a bounded, versioned message envelope with session identifier, feature, message sequence/epoch and typed payload. Protobuf fields get stable IDs. For streams, use length framing and check lengths before allocation. Reject unsupported major versions and unknown privileged commands. Datagrams use a compact bounded schema.

Message families:

- `Hello, HelloAck, Capabilities`
- `PairRequest, PairApprove, PairReject` (only in restricted pairing flow)
- `SessionRequest, SessionAccept, SessionReject, SessionStop, Heartbeat`
- `InputLeaseRequest, InputLeaseGrant, InputRelease, InputState`
- `KeyTransition, ButtonTransition, PointerState`
- `ClipboardOffer, ClipboardData`
- `DisplayOffer, MediaSignal, StreamStats`
- `FileOffer, FileAccept, FileChunk, FileComplete, FileCancel` (later)
- `ProtocolError`

No network message should expose arbitrary shell execution, arbitrary local file reads, or unscoped OS API commands. Use current authenticated session ID and permission checks at the action boundary. Reject replay/invalid ownership epoch. Disable QUIC 0-RTT for action-bearing requests. Keepalive failure must release input, close active media, and clear sensitive session state.

Suggested initial limits (tune with tests; not protocol promises): bounded control frames up to 64 KiB, UTF-8 clipboard up to 1 MiB on a dedicated data channel, a limited number of peers and concurrent streams, handshake/pairing rate limit, per-session bounded queues, and timeout for pending requests. Negotiate or explicitly reject larger payloads instead of unbounded allocation.

### 5.4 Session lifecycle

```mermaid
stateDiagram-v2
    [*] --> Discovered
    Discovered --> Pairing
    Pairing --> Trusted: identities verified + approval
    Pairing --> Discovered: reject/timeout
    Trusted --> Connecting
    Connecting --> Connected: authenticated
    Connecting --> Trusted: failure
    Connected --> Requested: permission requested
    Requested --> Active: accepted
    Requested --> Connected: rejected
    Active --> Connected: stop + release resources
    Active --> Trusted: disconnect + cleanup
    Connected --> Trusted: disconnect
    Trusted --> Discovered: revoke trust
```

Locked screen, sleep, display removal, permission revocation, and network interface changes are explicit state changes. Reconnect does not silently restore a sensitive session unless the user's policy expressly permits it; MVP asks for confirmation.

### 5.5 Internet connectivity (future)

No WAN server for MVP. If later necessary, evaluate authenticated signaling and STUN/TURN/ICE, relay deployment, traffic costs, abuse controls and remote session security. Preserve end-to-end identity across a relay. Internet latency depends on physical distance and route quality; do not advertise a fixed value.

## 6. Feature engineering specifications

### 6.1 HyperShare (keyboard and mouse)

**Flow:** Native input capture → edge detection → active input ownership/lease → normalization → network → validate lease/sequence → native injection.

- Represent device arrangement as monitor rectangles connected by edges; support negative origins, differing DPI/scales, multi-monitor gaps and rotation.
- Start with explicit connect/control action; add edge switching once basic input is stable.
- Normalize key events using physical key identity plus modifier state; use layout-aware mapping and test non-US keyboards. Keep text input and key shortcuts distinct.
- Reliable keys/buttons in order; attach necessary position/sequence barrier to clicks so stale motion cannot change click location. For datagrams, reconcile cumulative motion or send position snapshots per ownership epoch.
- One active owner per receiver for input. Reject event loops and stale events after handoff.
- On timeout, crash recovery, disconnect, sleep or emergency shortcut: release all injected keys/buttons and restore local input control.
- Text clipboard only first; explicit enable switch, source version, echo prevention, size limit, and no history by default. Do not transfer password fields automatically by promising detection of all sensitive clipboard content.
- Do not attempt to bypass secure desktops, accessibility authorization, or OS injection restrictions.

**Acceptance:** Bidirectional switching on supported pairs; tested punctuation/modifiers/layouts; no stuck keys after repeated forced disconnects; p95 latency measured under idle and media/file load.

### 6.2 GhostDisplay (mirroring and true extended screen)

Important distinction: **Mirroring** streams an existing monitor/window. **Extended display** must create an actual OS-recognized extra monitor on the sending/host computer; receiver laptop merely renders the stream.

```mermaid
flowchart LR
    CAP["OS capture / virtual monitor frames"] --> GPU["GPU surface / color conversion"]
    GPU --> ENC["Low-latency hardware encoder"]
    ENC --> NET["WebRTC / network"]
    NET --> JIT["Adaptive jitter/reorder buffer"]
    JIT --> DEC["Hardware decoder"]
    DEC --> VIEW["Native display viewer"]
```

Implementation sequence:
1. Capture an existing monitor with visible consent controls.
2. Build local preview test and GPU format negotiation.
3. Encode/decode locally; record frame timings and actual hardware path.
4. Stream one monitor over a wired LAN; use default 1080p60 goal.
5. Replace unnecessary CPU copies with native GPU surfaces where supported.
6. Add resolution/FPS/bitrate negotiation and adaptation; tune jitter buffer (GStreamer webrtcbin documents 200 ms default; do not accept that as a low-latency configuration).
7. Use bounded pre-encode frame queues and discard obsolete raw frames before encoding; handle encoded reference dependencies and keyframe recovery correctly.
8. Optimize text readability, chroma/color conversion, cursor rendering, vsync/presentation and display rotation.
9. Add true extended display only after supported host virtual-display integration works. Tear it down on session end and restore layout safely.
10. Add 4K, high refresh, multiple displays, touch and USB mode only with separate capability and latency tests.

For reference, 1920×1080 RGBA at 60 FPS is about 498 MB/s of raw data; 3840×2160 at 60 FPS is about 1.99 GB/s. Extra copies are expensive. Measured zero-copy capability matters more than using a particular GUI toolkit. Do not pass raw frames as base64/JSON through WebView IPC.

**Acceptance:** Receiver renders correct monitor, no unauthorized capture, 30-minute streaming reliability test, frame-drop and latency statistics, hardware/software decode indicators, documented conditions. True extension additionally requires OS display settings to show the extra display, windows can move into it, and cleanup works after loss of connection.

### 6.3 StreamForge (camera and audio)

**Camera pipeline:** Physical/authorized remote camera source → capture → format negotiation → optional GPU effects → preview → platform virtual camera endpoint.

**Audio pipeline:** Microphone → bounded real-time audio blocks → optional noise suppression/AEC → resample/format negotiation → platform virtual microphone endpoint.

- Implement local preview and pass-through before AI effects.
- Select camera/mic with OS consent. Visible camera/microphone active status; stop releases resources.
- Virtual device must appear in at least two representative applications per supported OS.
- Handle 48 kHz audio baseline, sample rate conversion, channel layout, clock drift, hot unplug and device switching.
- Noise suppression: RNNoise/DeepFilterNet candidates; measure real-time factor, added latency and speech quality against noisy and clean reference clips.
- AEC requires playback reference and timing alignment; noise suppression alone is not echo cancellation.
- Background removal and tracking are optional, later, local-only effects. Release unused GPU/model resources; consider lower FPS/resolution on weak hardware.
- Remote phone as camera is future mobile work; remote desktop camera streaming may reuse WebRTC pipeline first.
- Prevent routing feedback loops; do not install system-wide device without user approval.

**Acceptance:** Native virtual camera is selectable and produces correct frames in two target apps, local mic processing is stable, clean disconnect/uninstall, no hidden capture, measure CPU, latency and quality.

### 6.4 Supporting Transfer module (after M2)

Offer files with filename, declared size and metadata; recipient selects destination and confirms. Restrict paths to chosen directory, reject traversal/symlink escape, collision or unsafe overwrite, and sanitize untrusted filenames. Write partial files atomically, hash final data, verify length, then move into place. Never execute received files. Resume and folder transfers are later. Throttle bandwidth when Control or Display is active.

## 7. Native platform plan and feasibility gates

Initial product-support targets (not verified yet): Windows 11 x64; macOS 14+ Apple Silicon; Ubuntu 24.04-class and a selected Fedora release, GNOME/KDE Wayland plus tested X11. Expand Windows ARM64, Intel macOS and other Linux distributions after evidence. Record exact OS version, GPU, compositor, portal/runtime versions in test results.

| Capability | Windows | macOS | Linux |
|---|---|---|---|
| Screen capture | Windows.Graphics.Capture / DXGI | ScreenCaptureKit | ScreenCast portal + PipeWire, X11 fallback |
| Input capture/injection | Win32 hooks/raw input + SendInput | CGEvent taps/posts with required accessibility/input monitoring grants | InputCapture/RemoteDesktop portals + libei, X11 XTest as supported |
| True virtual display | IddCx / UMDF with WDK | Hard gate: verify supported host-display route; mirror fallback if absent | Portal VIRTUAL source or compositor-specific supported extension |
| Camera | Media Foundation / native camera backend | AVFoundation | PipeWire / V4L2 |
| Virtual camera | MFCreateVirtualCamera (Win11) + custom media source | CoreMediaIO camera system extension | v4l2loopback when supported/installed |
| Virtual microphone | Supported native audio endpoint/driver; investigate signing | CoreAudio supported audio plug-in/driver route | PipeWire virtual source |
| GPU codec | D3D11 hardware path; vendor-specific encoder where appropriate | VideoToolbox | VA-API / NVENC and supported GPU stack |
| Secrets | OS credential store | Keychain | Secret Service / suitable desktop credential broker |
| Packages | Signed installer and optional approved driver installer | Signed/notarized app, optional extension | AppImage/deb/rpm or other validated package; portal/module dependencies documented |

### Platform reality checks

- WGC/ScreenCaptureKit are screen capture APIs, not virtual-monitor creation APIs.
- Windows input injection is restricted by UIPI. Do not elevate just to evade integrity restrictions.
- Linux Wayland differs across compositor/portal implementations. Probe runtime capability; no mandatory root or broad /dev/uinput access to bypass permissions.
- macOS virtual display is the largest unknown. Some third-party implementations rely on undocumented APIs; do not present those as stable supported APIs. If no acceptable path exists, ship macOS mirroring first and label true extension unavailable/experimental.
- Driver/extension distribution is part of engineering, not an afterthought. Windows driver signing and macOS signing/notarization may require certificates, enrollment and cost. Do not instruct ordinary users to disable OS security to install Nexus.
- Linux v4l2loopback may require an installed/signed kernel module and distro-specific steps. Keep virtual camera optional if absent.

### Gate checklist (run in first 2 weeks)

| Spike | Evidence to capture | Decision if fails |
|---|---|---|
| A: Native input | Send/capture a harmless test event in test app, with user permission, all target OSes | Narrow baseline; implement supported adapter next |
| B: Screen capture | Native preview with permission flow and timestamps | Mirror mode blocked on that backend; do not fake support |
| C: Hardware media | 1080p60 local encode/decode, negotiated codec, surfaces/memory copies, CPU | Select supported codec or explicit software fallback |
| D: Virtual display | Create/tear down OS-visible extra monitor on host | Gate true extension per OS; retain mirroring |
| E: Virtual camera | Test camera device appears in two apps | Gate camera module until supported installer/extension works |
| F: Virtual microphone | Pass-through virtual audio endpoint recognized | Gate mic module; preview-only remains viable |
| G: Packaging and licensing | Install/uninstall on clean machine, signing/redistribution requirements documented | Select alternate dependency/path or defer feature |

Use the actual hardware. VM-only tests cannot prove real display, GPU, camera and input integration.

## 8. Repository layout and development environment

```text
nexus/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── apps/
│   ├── desktop/             # React/Vite + src-tauri
│   └── cli/                 # Debug and integration harness
├── crates/
│   ├── nexus-core/          # lifecycle, permissions, topology, config
│   ├── nexus-protocol/      # typed wire messages, validation, versions
│   ├── nexus-transport/     # discovery, QUIC, authenticated sessions
│   ├── nexus-input/         # normalized input state, ownership, clipboard
│   ├── nexus-media/         # capture/encode/transport/decode graph
│   └── nexus-platform/      # platform traits + adapters (cfg)
├── native/
│   ├── windows/             # WDK / COM components where needed
│   ├── macos/               # Swift/Obj-C extensions/bridges
│   └── linux/               # optional packaging / integration
├── proto/                   # versioned protocol schemas
├── spikes/                  # small experiments, not production code
├── benchmarks/
├── integration-tests/
├── docs/
│   ├── MASTER_PLAN.md
│   ├── architecture.md
│   ├── protocol.md
│   ├── threat-model.md
│   ├── compatibility.md
│   ├── benchmark-method.md
│   ├── adr/
│   └── development/
├── scripts/
├── .github/workflows/
├── README.md
├── LICENSE                  # finalize after license decision
├── SECURITY.md
└── CONTRIBUTING.md
```

Keep dependency direction acyclic: protocol has no platform/UI dependency; transport depends on protocol; input and media implement platform interfaces and emit typed events; core supervises them; apps depend on core. Native extensions are integrated through documented boundaries rather than importing all of core.

### Setup checklist

- [ ] Git, Rust stable toolchain and required targets; pin version after compiling on all three OSes.
- [ ] Node.js LTS and package manager for dashboard; lock dependencies.
- [ ] Windows: Visual Studio Build Tools/SDK, WDK only for optional driver work, WebView2/runtime requirements.
- [ ] macOS: Xcode/Command Line Tools, system framework access, investigate signing/notarization and extensions.
- [ ] Linux: distro-specific Tauri/WebKitGTK, build tools, PipeWire/portals, libei as required, GStreamer dev/runtime packages.
- [ ] GStreamer plugin inventory on each machine; prove capture and encode/decode plugin availability.
- [ ] Desktop test machines on same wired LAN and Wi-Fi; one slower machine and multiple keyboard layouts.
- [ ] License/SBOM process and CI secrets policy.

Exact package install commands will depend on the selected OS release and package-manager availability; document verified commands in `docs/development/`. Do not run unknown install scripts with admin privileges just to unblock a spike.

Suggested local quality commands (after project workspace exists):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Optional tools installed separately:
cargo nextest run --workspace
cargo deny check
cargo audit
# During benchmark phase:
cargo bench --workspace
```

Use target-specific CI feature sets (not blindly all features on all OSes). Add frontend typecheck, lint, unit tests and build to desktop workflow; execute end-to-end OS tests separately on real desktops.

## 9. Execution plan — follow in this exact order

Weeks are estimates for a solo developer working consistently, not deadlines. Some phases overlap only if prerequisites pass. A polished cross-platform product can take 6–12+ months; driver feasibility can extend or narrow scope.

### Phase 0 — Discovery, risk spikes and architecture (Weeks 1–2)

**Goal:** Reduce the expensive unknowns before production implementation.

- [ ] Day 1: Create repository, write scope, ADRs, threat model outline, compatibility matrix and issue board.
- [ ] Day 2–3: Set up Rust/Cargo toolchain and native SDKs; create CLI diagnostic command and basic native OS capability probes.
- [ ] Day 3–4: Verify capture APIs on representative machines, consent UX, native preview and frame timestamps.
- [ ] Day 4–6: Test keyboard/mouse capture and harmless injection in an explicitly authorized test window; document exclusions.
- [ ] Day 6–8: Build GStreamer hardware encode/decode spike and local frame measurement. Test deployment/runtime/plugin availability.
- [ ] Day 8–10: Research and prototype actual OS-recognized virtual displays and safe removal; test Windows IddCx path; document macOS and Linux limits.
- [ ] Day 10–12: Verify local virtual camera/audio paths, installer and signing requirements. Decide supported baseline feature matrix.
- [ ] Day 13–14: Review source licenses, selected media stack, dependency compatibility. Update ADRs and risks.

**Exit gate:** Evidence files or logs for spikes A–G. Choose real supported capabilities. If native hardware unavailable, mark gate blocked; schedule real hardware test, not a false pass.

### Phase 1 — Core and secure LAN transport (Weeks 3–4)

Build a CLI first; no polished UI.

- [ ] Create Cargo workspace and minimal core, protocol, transport, platform and CLI libraries/binary.
- [ ] Define v1 protocol envelope, enums, frame limits and malformed message tests.
- [ ] Add configuration directory and atomic config writes.
- [ ] Implement key generation/storage using reviewed standard libraries and OS credential store.
- [ ] Implement mDNS discovery + manual address; deduplicate discovered/known peers.
- [ ] Implement QUIC client/server with explicit fingerprint verification and restricted pairing flow.
- [ ] Pair using out-of-band peer authentication and approvals; persist trust after verification.
- [ ] Implement authenticated session handshake/capability exchange.
- [ ] Add session supervisor, heartbeat, cancellation, timeout, reconnect and trust revocation.
- [ ] Add RTT/connection statistics, structured redacted logs and CLI commands.
- [ ] Test unauthorized peer, wrong identity, malformed packets, version mismatch, duplicate connections and network interruption.
- [ ] Run two physical devices and commit logs/benchmark baseline. Review threat model.

**Exit gate:** Two computers securely discover and pair; reconnect authenticates pinned trust; revoked or spoofed peer cannot start a session; no privileged input/capture features exist yet.

### Phase 2 — HyperShare and clipboard (Weeks 5–8)

**Week 5: Native input backend**
- [ ] Capture/inject interfaces and mock backend.
- [ ] Explicit Control session request, approval, active ownership lease.
- [ ] Implement first native backend and test with a second authorized endpoint.
- [ ] Reliable key/button transitions, sequence and epoch tests.
- [ ] Emergency disconnect and release-all behavior.

**Week 6: Mouse + device topology**
- [ ] Pointer motion datagram format, loss and stale-state handling.
- [ ] Edge crossing and device topology validation.
- [ ] Mixed DPI, negative coordinates, dual monitor and keyboard layout tests.
- [ ] Local input restoration on failure.

**Week 7: Cross-platform + clipboard**
- [ ] Add remaining supported Windows/macOS/Linux adapters.
- [ ] Explicitly surface required permission and unavailable capabilities.
- [ ] Text clipboard sync, loop prevention, bounds and user opt-in.
- [ ] Repeated unplug/sleep/lock/revoke interaction tests.

**Week 8: Dashboard and alpha**
- [ ] Tauri dashboard for device list, pairing, permissions and Control layout.
- [ ] Tray status, active permissions display, stop button.
- [ ] Package supported OS installers/binaries; document limitations.
- [ ] Benchmark against chosen comparison tools using identical conditions.
- [ ] Tag v0.1-alpha only after acceptance tests.

**Exit gate:** First genuinely useful local application; supported peers can share input safely with reliable recovery. Publish actual p50/p95 and compatibility rather than claims.

### Phase 3 — GhostDisplay: native mirroring (Weeks 9–14)

**Week 9: Media graph**
- [ ] Define capture source, frame timestamp, surface type, format, encoder and renderer contracts.
- [ ] Implement native preview on first host OS.
- [ ] Establish media session permission and capability negotiation.

**Week 10: Encoding and decoding**
- [ ] Build GStreamer pipelines with available hardware codec path.
- [ ] Implement codec negotiation and explicit fallback.
- [ ] Measure encode/decode time and queue depth; verify actual hardware usage.
- [ ] Render decoded frames in native viewer.

**Week 11: Transport**
- [ ] Exchange WebRTC SDP/ICE over authenticated QUIC.
- [ ] Bind media fingerprints and session to verified device.
- [ ] Establish direct LAN media stream; use bounded signaling.
- [ ] Tune jitter/latency, receiver stats, renegotiation/cleanup.

**Week 12: Performance**
- [ ] Minimize memory copies with GPU interop.
- [ ] Adapt bitrate/FPS; discontinue stale raw frames safely.
- [ ] Test wired/Wi-Fi, packet loss, jitter, heat, slow CPU/GPU.
- [ ] Add input/file traffic competition tests.
- [ ] Optimize text/cursor quality and display presentation.

**Weeks 13–14: Cross-platform**
- [ ] Add other supported senders and native viewers.
- [ ] Test different resolutions/refresh rates/monitors/codecs.
- [ ] Build packaged native player/runtime; verify clean machines.
- [ ] Publish v0.2 preview with screen mirroring (no unsupported extension promises).

**Exit gate:** Stable 1080p60 engineering goal or clearly documented achieved lower setting; actual screen-to-screen p50/p95, native permission behavior and 30-minute sustained test published.

### Phase 4 — GhostDisplay: true extended display (Weeks 15–22+)

Start only on platforms that passed virtual-display gate D. Parallel research is okay; do not make unsupported macOS/Linux extension a blocker for Control or mirroring.

- [ ] Define virtual monitor lifecycle: request, mode list, create, select, stream, removal.
- [ ] Implement Windows IddCx driver route with correct native tooling and supported signing plan.
- [ ] Probe Linux portal/compositor VIRTUAL support and implement verified backend.
- [ ] Evaluate macOS supported path; if unverified, keep mirroring-only and do not promise broad parity.
- [ ] Handle host display arrangement, change resolution/refresh and recover after shutdown.
- [ ] Verify that OS sees an actual extra monitor and applications can move to it.
- [ ] Test hotplug, multiple displays, display sleep and reconnect; teardown removes virtual device safely.
- [ ] Optional high resolution/refresh only after stable low-latency baseline.
- [ ] Native driver installer/uninstaller and clean-machine tests.
- [ ] Tag v0.3 on supported platforms, with feature flags on others.

**Exit gate:** At least one production-feasible actual extended-display path; supported platform(s) documented. Drivers must not require ordinary users to disable security.

### Phase 5 — StreamForge: pass-through studio (Weeks 23–28+)

- [ ] Camera/mic enumerators with permission status and hotplug events.
- [ ] Local camera preview, capture formats and audio pass-through.
- [ ] Implement first platform virtual-camera adapter.
- [ ] Verify in two real apps per supported OS, handle device busy/errors.
- [ ] Implement virtual microphone adapter where supported, audio resampling and route safety.
- [ ] Add volume meter, device selection, enable/disable, session indicator.
- [ ] Implement optional noise suppression with measured real-time performance.
- [ ] Evaluate echo cancellation with playback reference separately.
- [ ] Reuse media pipeline for optional authorized remote camera sources.
- [ ] Add camera/mic support matrix, privacy tests and installer cleanup.
- [ ] Tag v0.4 Studio preview.

**Exit gate:** Reliable local virtual device integration where advertised; low-latency audio/video measured; no background capture after stop.

### Phase 6 — Enhancement, Transfer and integration (Weeks 29–34+)

- [ ] Explicit file offer/accept, size/path bounds, progress and checksum.
- [ ] Transfer throttling during input and media sessions; atomic completion.
- [ ] Cross-device clipboard/drag-and-drop design if stable baseline allows.
- [ ] Studio quality improvements; model licensing and optional download/offline behavior.
- [ ] Optimize high-refresh/4K modes only if hardware/network allow.
- [ ] Accessibility, localization readiness, keyboard navigable dashboard.
- [ ] Coordinate concurrent sessions so input, display and Studio do not conflict.
- [ ] Profile resource usage on low-power laptops; fix regressions.

### Phase 7 — Quality, security and public release (Weeks 35–40+)

- [ ] Threat model review, independent security review if practical, fuzzing and negative tests.
- [ ] Multi-OS integration matrix, endurance test and actual driver/extension install/uninstall.
- [ ] Reproducible build instructions; lockfiles and dependency SBOM.
- [ ] Code-sign/notarize release artifacts where required; verify signatures and checksums.
- [ ] Regression baseline and publish benchmark methodology (compare same conditions).
- [ ] User docs, troubleshooting, security disclosure process, licenses/attributions.
- [ ] Limited beta and feedback; triage severity/blockers.
- [ ] Tag v1.0 only for a stable, documented supported feature set.

A public version can be useful before all experimental capabilities ship. Avoid presenting a mirror-only client as an extended display and do not claim full Win/Mac/Linux parity if a feature is still gated.

## 10. Day-by-day first 30 development days

Starting from the 9-phase sequence, this is a concrete work queue. If a gate takes longer, shift subsequent dates.

| Day | Task | Deliverable / proof |
|---:|---|---|
| 1 | Initialize repo, scope and ADRs | README + architecture + threat model skeleton |
| 2 | Rust/Node/native setup + CI | Minimal workspace compiles |
| 3 | Platform probe framework | Actual capability output, no fake flags |
| 4 | Windows capture/input spike | Local preview and safe test event |
| 5 | macOS capture/input spike | Permission flow and local preview |
| 6 | Linux portal/input spike | GNOME/KDE behavior documented |
| 7 | Local codec spike | Measured 1080p encode/decode |
| 8 | Native renderer/GPU surface test | Record copies, CPU/GPU and timing |
| 9 | Windows virtual display spike | Actual extra monitor or documented blocker |
| 10 | macOS/Linux extension research | Evidence, fallback policy |
| 11 | Virtual camera/audio spike | Device appears or recorded blocker |
| 12 | Packaging/codecs/license review | Plugin/license inventory and signing plan |
| 13 | Review architecture + update ADRs | Scoped supported-feature matrix |
| 14 | Scope and feasibility gate | Go/no-go per capability |
| 15 | Workspace core/protocol/CLI | Versioned schema and mock tests |
| 16 | Config and key persistence | Atomic writes and credential errors tested |
| 17 | mDNS discovery | Two devices visible |
| 18 | QUIC transport | Basic encrypted handshake |
| 19 | Peer identity verification | Reject wrong peer |
| 20 | Pairing consent/fingerprint flow | Verified pair saved |
| 21 | Handshake + capability exchange | Compatible feature intersection |
| 22 | Session lifecycle/permission model | Request, accept, reject, stop |
| 23 | Heartbeat, reconnect, revoke | Forced disconnect and rejected trust |
| 24 | RTT diagnostics and logging | Actual measurements no secret content |
| 25 | Core integration tests | Negative tests and two-host log |
| 26 | Input types and mock backend | Reliable state machine unit tests |
| 27 | Native input capture first OS | Authorized test input events |
| 28 | Native injection first OS | Input displayed in test window |
| 29 | Lease + reliable keyboard/buttons | Safe remote control test |
| 30 | Emergency release + demo | No stuck keys after forced disconnect |

## 11. Security and privacy (release-blocking)

### Threat model

Threats: malicious LAN peers, mDNS impersonation, replay, compromised trusted peer, unsafe local IPC, malformed media or protocol frames, denial of service, unintended file overwrite, silent camera/screen capture, clipboard leakage, unsafe update, supply-chain compromise.

| Threat | Required defense |
|---|---|
| Impersonation / MITM | Out-of-band fingerprint verification, pinned device identities, authenticated sessions; media fingerprint binding. |
| Unauthorized input or capture | Per-feature grants, explicit visible sessions, active input lease, revocation and OS consent. |
| Replay / stale input | Session identifier + sequence/epoch validation; no action via 0-RTT; disconnect cleanup. |
| Malicious message/resource exhaustion | Bounded parsing, limits/timeouts, rate limits, fuzzing, backpressure, no arbitrary command execution. |
| Compromised WebView | Restricted Tauri capabilities/scopes, strict CSP, local bundled content, no secrets or frame data in frontend; check commands server-side. |
| Unsafe local IPC/native adapters | Same-user authentication/access control, narrowly scoped APIs, validate shared handles, minimal privileges. |
| File transfer abuse | Explicit acceptance and destination, path confinement, checked sizes/hashes, atomic writes, no execution. |
| Privacy leakage | No clipboard contents, keystroke values, frames, audio, credentials or raw SDP in routine logs; sanitize user-exported diagnostics. |
| Lock screen / sensitive desktop | Stop or obey OS block; never bypass restrictions. |
| Supply chain / updates | Review dependencies/licenses, SBOM, signed artifacts and update verification, CI secret isolation. |

Every privileged action checks authenticated peer, active session, feature grant and local state. UI controls alone are not security. Start/stop indicators cannot be hidden by the peer. Remote access should not start automatically on open Wi-Fi.

Publish SECURITY.md with private vulnerability-reporting route. Before release, review certificate rotation and trust reset, revocation, signed installer and update process. No claim of security certification without independent evidence.

## 12. Benchmark and performance engineering

### 12.1 Definitions and targets

| Metric | MVP engineering goal | Later target |
|---|---|---|
| Discovery time | p95 under 3 s on tested LAN | Under 2 s |
| Input delivery | p95 under 10 ms wired LAN | Under 5 ms |
| Screen-to-screen latency | median under 50 ms, publish p95 | ~20 ms on optimized supported hardware |
| Resolution/FPS | 1080p60 | 4K60; 120 FPS experimental |
| Idle CPU | Under 2% on documented reference hardware | Under 1% |
| App startup | Under 2 s on reference hardware | Optimize based on median/p95 |
| Audio processing | Added latency under 30 ms | Under 20 ms |
| Bulk file transfer | Stable, bounded; do not degrade input/media | Near useful available bandwidth without contention |

These are **targets**, neither measured results nor guarantees. Display refresh interval alone can add several milliseconds. WAN performance cannot be promised. Startup, CPU and memory depend on WebView and platform services: report total process-tree usage, not only Rust process.

### 12.2 Measure the right latency

- **RTT:** network round trip (QUIC health measurement), not video latency.
- **Input delivery:** capture timestamp to injection receipt/ack; synchronized clocks or calibrated roundtrip methodology; report uncertainty.
- **Screen-to-screen / capture-to-present:** source visible change to receiver visible change. Use an external high-speed camera showing both displays or calibrated timestamp method.
- **Input-to-photon:** remote user action through network + application response + video/render path; external measurement.
- **Audio:** added processing delay and end-to-end delay measured by loopback/test signal; distinguish buffering/model lookahead from compute time.

Instrument capture, conversion, encode, packet send/receive, queue length, decoder, presentation and dropped frames. Use monotonic clocks locally; do not subtract independent unsynchronized clocks and call it latency. Record p50/p95/p99, not only best case.

### 12.3 Test matrix

| Environment | Test |
|---|---|
| Wired LAN, low loss | Baseline 1080p60; input only and concurrent media |
| Wi-Fi, shared network | Jitter, interference and bitrate adaptation |
| Simulated loss/reorder/delay | Degraded media, input state reconciliation, reconnect |
| Concurrent file transfer | Control responsiveness and media stability |
| Low-end machine / software codecs | CPU load, fallback FPS, frame drops |
| Different GPUs and OSes | Hardware detection, memory copies, correctness |
| Long run (30 min minimum; later multi-hour) | Memory, heat, resource leaks, reconnection |
| Sleep/lock/hotplug/change display | Safe teardown and user-visible recovery |

Comparison candidates: Deskflow/Lan Mouse for input, Moonlight/Sunshine or relevant display products for streaming, OBS virtual camera/appropriate noise suppression tools for studio. Verify features/licenses and matching test conditions; do not compare a gaming capture path against a virtual-display path as though they were identical.

Benchmark reports include commit SHA, build flags, OS version, hardware, codec/bitrate/FPS/resolution, network type, refresh rate, sample count, instrumentation and deviations. Publish raw aggregate results and scripts without private screen/audio content. No marketing claim until reproduced.

## 13. Test plan and definition of done

### Automated

- **Unit:** protocol validation, session state transitions, trust revocation, topology coordinate mapping, clipboard dedupe, input press/release state.
- **Property:** malformed/unknown message types, pointer sequence/state, modifier release, rectangle coordinate mapping, framing and length bounds.
- **Fuzz:** untrusted wire decoders, pairing inputs, file metadata and media signaling parser integration where possible.
- **Integration:** mock backend and two peers, both valid and invalid authentication, consent mismatch, disconnect while holding keyboard/mouse buttons, session cancellation, no input after revoke.
- **UI:** pairing/permissions/error screens, layout editor, stop button, accessible keyboard flow. Test with mock core; no fabricated status shown in production.
- **Native E2E:** real OS inputs, hardware capture/codec, drivers and virtual devices; verify permission denial, clean install/uninstall, sleep and crash recovery.

### Release gates

- [ ] CI on intended OS targets green; relevant tests and lint pass.
- [ ] Every claimed capability passes documented real hardware tests.
- [ ] No known critical security blocker; unsafe code reviewed and boundaries documented.
- [ ] No stuck input after forced disconnect and no continued capture after stop.
- [ ] Revoked devices denied; unauthorized peers cannot access any feature.
- [ ] Packages and optional drivers install/uninstall safely under normal OS security settings.
- [ ] Performance claims trace to real reproducible benchmark logs.
- [ ] Versioned protocol, migration and compatibility behavior documented.
- [ ] License/notice/SBOM and verified release signatures included.
- [ ] User-facing limitations, troubleshooting and feedback/vulnerability channels available.

For each feature PR require: acceptance criteria; tests; supported/unsupported platforms; privacy/security review; performance impact if hot path; docs updated. UI-only demos are not engine-completion evidence.

## 14. CI/CD and release workflow

1. On pull request: formatting, lint, target-specific builds, Rust/TS tests, protocol tests, dependency audit.
2. On main: integration test and benchmark smoke test; build artifact per OS.
3. On tagged release: clean build with pinned dependencies in protected workflows; assemble limited GStreamer runtime and native components.
4. Separate signing jobs with protected credentials; notarize macOS app, follow supported Windows driver-signing/distribution process, publish Linux checksums/signing metadata.
5. Clean-machine install + smoke test and uninstall; no developer SDK installed on test client.
6. Publish release notes, support matrix, actual benchmark data, checksums/signatures.
7. Update requires verification and user-visible release info; rollback plan documented. Avoid updating active media/input sessions without consent.

Suggested semantic versions (milestone labels, not calendar promises):

| Release | Features |
|---|---|
| v0.0.x | CLI prototypes, no production trust claims |
| v0.1 | Core + Control + text clipboard |
| v0.2 | Display mirroring |
| v0.3 | Extended monitor on supported hosts |
| v0.4 | Studio initial device integration |
| v0.5+ | Studio enhancements, Transfer, expanded support |
| v1.0 | Stable documented integrated workspace |
| v2.x | Internet Remote / Mobile after separate design/security review |

## 15. Risk register

| Risk | Severity | Mitigation / decision |
|---|---|---|
| macOS virtual display public route unavailable | Critical for full parity | Spike first; ship mirror fallback, do not promise unsupported feature. |
| Linux compositor/portal fragmentation | High | Capability probe; select explicit tested GNOME/KDE/X11 targets. |
| Windows driver signing/distribution cost | High | Investigate early, use optional driver package, budget certificates/testing. |
| GStreamer packaging/codec patent or plugin licensing | High | Audit plugin subset and redistribution; negotiate alternative codecs; avoid unsupported bundles. |
| Hardware GPU zero-copy incompatibility | High | Measure interop and offer transparent, slower fallback. |
| Remote input stuck or routed incorrectly | High | Ownership lease, reliable transitions, state reconciliation, emergency release and fault tests. |
| Audio clock drift and feedback | High | Resample/clock alignment, route tests, explicit source selection. |
| Excess network buffering/congestion | High | Adaptive bitrate, bounded queues, appropriate jitter tuning, file throttling. |
| Security vulnerabilities in native media or protocol | Critical | Standard libraries, bounds/fuzz/updates, privilege minimization and consent. |
| Solo developer scope creep | High | Deliver Core/Control first, keep modules optional and backlog features gated. |
| Strong existing free competitors | Medium–High | Validate real user pain; show integration quality plus actual performance, not "written in Rust." |

## 16. Product validation and open-source launch

- Interview users who mix Windows/macOS/Linux devices. Validate top workflow: keyboard sharing, additional monitor, camera/audio, or some combination.
- Search public issues for connectivity, latency, permissions, Wayland and device compatibility complaints; record links, date, affected version and how Nexus will test the gap.
- Define differentiator: one secure pairing + one device topology + independently lightweight feature sessions + public benchmarks. Do not claim novelty or exact superiority without evidence.
- Publish README showing actual supported feature matrix and short real demo videos; separate planned features from released ones.
- Provide setup guides, architecture overview, ADRs, beginner-friendly issues, contribution policy, security disclosure instructions and license.
- Keep core free/open-source if that remains the product goal. Optional future hosted relay must disclose infrastructure costs; LAN mode should stay usable without one.
- Keep third-party reference projects separate; respect licenses, notices and copyrights. Use an original UI/design.

## 17. Immediate backlog and what to do today

Use a board with statuses: Backlog → Ready → In progress → Review/Test → Done → Blocked. One issue should include goal, dependencies, implementation steps, acceptance test and evidence.

| ID | Task | Depends on | Priority |
|---|---|---|---|
| NEX-001 | Repo structure, ADR and threat model | — | P0 |
| NEX-002 | Toolchain/SDK and hardware inventory | NEX-001 | P0 |
| NEX-003 | Native input spikes on target platforms | NEX-002 | P0 |
| NEX-004 | Native screen capture + media codec spike | NEX-002 | P0 |
| NEX-005 | Virtual display/camera/audio feasibility | NEX-002 | P0 |
| NEX-006 | Dependency/packaging/license decision | NEX-003–005 | P0 |
| NEX-007 | Cargo workspace + protocol skeleton | NEX-006 | P0 |
| NEX-008 | Identity and mDNS discovery | NEX-007 | P0 |
| NEX-009 | Authenticated QUIC + secure pairing | NEX-008 | P0 |
| NEX-010 | Sessions, permissions, reconnect, revoke | NEX-009 | P0 |
| NEX-011 | Input mock and native ownership engine | NEX-010 | P0 |
| NEX-012 | Cross-platform Control, clipboard, alpha dashboard | NEX-011 | P1 |
| NEX-013 | Media graph and native mirroring | NEX-004, NEX-010 | P1 |
| NEX-014 | Supported extended display | NEX-005, NEX-013 | P1 |
| NEX-015 | Studio pass-through and virtual devices | NEX-005, NEX-013 | P1 |
| NEX-016 | Optional file transfer and enhancements | NEX-012 | P2 |

**Aaj ka kaam:** NEX-001 aur NEX-002. Create empty repository and documentation, list available hardware, install verified tooling, and create platform capability-spike issues. Do not build a polished dashboard yet.

**First runnable CLI concept:** A `doctor` command prints OS, compositor/power environment, supported adapters, capture/GPU codec availability and required permissions. A `discover` command lists untrusted peers. Later add `pair`, `ping`, and `sessions` with explicit auth. These are proposed command names, not existing commands.

### Definition of project success

Nexus control, display and studio sessions share device identity, permissions, diagnostics and connection infrastructure; they are independently stoppable and do not silently degrade security. Supported devices work reliably without a mandatory account, and benchmark evidence supports any speed claim. The repository is buildable and testable by other developers. Publish feature limitations honestly.

## 18. Technical references and study map

These links are starting points for official documentation and public implementation research. Review exact versions, API availability and licenses at implementation time. Examples from existing projects are technical references, not a directive to copy proprietary designs or incompatible code.

### Official and technical documentation

- [Tauri process model](https://tauri.app/concept/process-model/) — core vs WebView separation.
- [Tauri security and permissions](https://tauri.app/security/) — trust boundaries and IPC.
- [Tauri capabilities](https://tauri.app/security/capabilities/) — restrict available frontend operations.
- [Quinn Connection API](https://docs.rs/quinn/latest/quinn/struct.Connection.html) — streams, datagram constraints.
- [RFC 9001 — Using TLS to Secure QUIC](https://www.rfc-editor.org/rfc/rfc9001.html) — TLS authentication and early-data replay considerations.
- [RFC 8827 — WebRTC Security Architecture](https://www.rfc-editor.org/rfc/rfc8827.html) — media fingerprints and authenticated signaling.
- [mdns-sd crate](https://docs.rs/mdns-sd/latest/mdns_sd/) — discovery API.
- [GStreamer WebRTC element](https://gstreamer.freedesktop.org/documentation/webrtc/index.html) — pipeline and jitter latency setting.
- [GStreamer hardware accelerated decoding](https://gstreamer.freedesktop.org/documentation/tutorials/playback/hardware-accelerated-video-decoding.html) — GPU memory and decode paths.
- [GStreamer sync and clocks](https://gstreamer.freedesktop.org/documentation/application-development/advanced/clocks.html) — pipeline latency compensation.
- [GStreamer licensing](https://gstreamer.freedesktop.org/documentation/frequently-asked-questions/licensing.html) — redistribution/plugin considerations.
- [Microsoft Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture) — consent and capture.
- [Microsoft DXGI desktop duplication](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/desktop-duplication-api) — GPU frames and metadata.
- [Microsoft IddCx](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/indirect-display-driver-model-overview) — indirect/virtual display driver.
- [Microsoft SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput) — input injection and UIPI.
- [Microsoft MFCreateVirtualCamera](https://learn.microsoft.com/en-us/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfcreatevirtualcamera) — virtual camera registration.
- [Microsoft driver attestation signing](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-attestation) — distribution requirements; confirm the production path for the chosen driver.
- [Apple ScreenCaptureKit](https://developer.apple.com/documentation/screencapturekit) — approved capture.
- [Apple VideoToolbox](https://developer.apple.com/documentation/videotoolbox) — native hardware codec integration.
- [Apple Core Media I/O camera extension](https://developer.apple.com/documentation/coremediaio/creating-a-camera-extension-with-core-media-i-o) — supported virtual camera integration.
- [Apple notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) — signed software distribution.
- [XDG InputCapture portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.InputCapture.html) — Wayland capture permission and EIS.
- [XDG ScreenCast portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html) — runtime capture source capabilities.
- [XDG RemoteDesktop portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html) — authorized remote input.

### Public reference implementations

| Repository | Study |
|---|---|
| [Lan Mouse](https://github.com/feschber/lan-mouse) | Rust input adapters, compatibility distinctions |
| [Deskflow](https://github.com/deskflow/deskflow) | Device topology, input/clipboard behavior, Wayland |
| [Sunshine](https://github.com/LizardByte/Sunshine) | Hardware capture/encode, low-latency streaming |
| [Moonlight](https://github.com/moonlight-stream/moonlight-qt) | Decode/render, session UX and benchmark comparison |
| [RustDesk](https://github.com/rustdesk/rustdesk) | Remote connectivity concepts; future module only |
| [LocalSend](https://github.com/localsend/localsend) | Local device sharing UX |
| [OBS Studio](https://github.com/obsproject/obs-studio) | Media sources, audio routing, virtual camera |
| [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) | Optional noise suppression |
| [go-macos/virtualdisplay](https://github.com/go-macos/virtualdisplay) | Example documenting private API risk, not an endorsed production dependency |

---

## Final architecture sign-off

**Recommended direction:** Rust shared runtime + narrowly scoped native adapters; Tauri settings/dashboard; Quinn/rustls control and data; GStreamer/WebRTC media; native renderer; LAN-first authenticated peer connectivity. Build Control first, then mirror, then verified extension and Studio. All three share peer identity, session/permission management and diagnostics.

**Still unverified:** actual platform spikes, OS-driver signing route, macOS virtual-display supported path, Linux per-compositor behavior, hardware zero-copy, dependency/model/codec distribution licensing, competitor market gap, and achieved performance. Every numeric target and timeline is a planning estimate. Update the plan based on evidence rather than adding unsupported promises.
