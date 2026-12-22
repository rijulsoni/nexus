# Phase 1 · Nexus Core on a local network

**Status** In progress. NEX-007 has a local implementation and an additional QUIC loopback test. A macOS Keychain identity command is implemented. Atomic display-name configuration and untrusted mDNS discovery are implemented. Manual certificate exchange with fingerprint checked trust, authenticated QUIC diagnostics, and server-side revocation checks are implemented. Bilateral pairing with live approval over mutual TLS is implemented in the CLI and the desktop app. Supervised sessions with heartbeats, reconnection, one incoming session per device and revocation on both sides are implemented and tested on one machine. The two-machine gate remains open.

**Demo goal** Two people on the same LAN can find each other's computers, approve pairing on both screens, measure round-trip time, restart, reconnect and revoke trust. After revocation, the other computer cannot reconnect without a fresh pairing.

## Starting point and dependencies

The Rust workspace already contains the CLI, `doctor` and the platform crate. The macOS Input Lab is a separate experiment. Keep it disconnected from the network. Phase 1 exposes diagnostics only. Keyboard, clipboard, capture, file transfer and remote commands stay out of the protocol.

The [master plan](MASTER_PLAN.md#phase-1--core-and-secure-lan-transport-weeks-34) schedules Phase 1 after feasibility review. The [hardware log](compatibility.md) still has open gates. I propose starting the local protocol work now and tracking the input and media experiments separately. Record dependency and license decisions for the transport and credential libraries before integrating them. Keep M0 open.

Development has used one Mac. A second physical computer is unavailable, so the real LAN acceptance exercise remains blocked. The current persistent identity adapter supports macOS Keychain. Windows and Linux need credential-store adapters before they can participate.

## Build sequence

Budget 11 focused development days, matching days 15–25 of the master plan. Hardware availability, security review and fixes can extend the schedule. Each block depends on the preceding deliverable.

| Days | Issue | Deliverable | Acceptance check |
| --- | --- | --- | --- |
| 1 | NEX-007 | Add Rust crates for protocol, core and transport. Define a length-framed protobuf v1 control envelope and a diagnostic handshake. | Two in-memory peers exchange Hello. Reject truncated, oversized and incompatible messages before dispatch. Existing doctor tests stay green. |
| 2 | NEX-008a | Add atomic configuration writes, a device identity and a credential-store adapter. Start with macOS Keychain and an in-memory test double. | Restart preserves identity. Interrupted writes preserve the last valid config. A locked store prevents persistent pairing. No private key enters config or logs. |
| 3 | NEX-008b | Add foreground listening, mDNS discovery and manual host/port entry. Expire stale results and distinguish identical display names. | Two local instances find each other. Manual entry works with discovery disabled. Neither route creates trust. |
| 4–6 | NEX-009 | Review a pairing decision record, then implement Quinn/rustls transport, restricted pairing, out-of-band identity comparison and bilateral approval. | Both sides verify the peer and approve before normal sessions are allowed. Rejection, timeout, changed identity and interrupted pairing cannot authorize a session. |
| 7–9 | NEX-010 | Negotiate versions and diagnostic capabilities. Supervise sessions, heartbeat, cancellation, duplicate connections, reconnect and revocation. | One live session per pair. Network loss clears stale sessions. Reconnect rechecks pinned identity. Revocation closes the session and blocks retries across restart. |
| 10 | NEX-010a | Add ping, session status and redacted diagnostic output. | Report sample count, failures and p50/p95 RTT. Test log output for accidental secrets and identifiers. |
| 11+ | NEX-010b | Run the two-machine acceptance exercise, review the threat model and record results. | All exit checks below pass on real devices. Record failures and retest after fixes. |

## Target CLI walkthrough

Keep one foreground process per device. The listener displays pairing prompts and accepts local session commands. This avoids adding a background service or local IPC for the first release.

1. On B, run `nexus listen`. On A, run `nexus discover`. Confirm B appears as untrusted.
2. On A, run `nexus pair <host:port>`. Compare the displayed identities on both screens and approve on both devices. Repeat once with approval denied before testing success.
3. On A, run `nexus connect <peer-id>`. In the interactive session, run `ping 100` and `sessions`.
4. Restart both processes. Repeat the connection with saved trust. Interrupt the network and observe cleanup and recovery.
5. On B, run `revoke <peer-id>` during the session. Retry from A immediately and after restarting B. Both attempts must fail.

## Review before enabling LAN pairing

- Document how both devices verify the expected peer identity, how approval is bound to the live connection, and how partial approvals expire. Review key replacement and recovery. Do not silently replace an identity.
- Keep discovery separate from authorization. Restrict unpaired traffic to pairing, bound pending requests and disable early data for actions. Reject control frames over 64 KiB before allocating payload storage.
- Exercise malformed frames, unknown privileged commands, duplicate sessions, a copied display name, a different identity at a known address and revocation during reconnect.
- Use isolated test identities, ephemeral ports and temporary config directories in automated tests. Keep normal CI independent of multicast and real credential stores.

## M1 exit checklist

- [ ] Formatting, Clippy, workspace tests and two-process loopback tests pass.
- [ ] Two physical computers complete the walkthrough with discovery and manual entry tested separately.
- [ ] Wrong identity, denied approval and revoked trust fail closed. No network path can invoke the Input Lab or another privileged action.
- [ ] Record OS versions, build revision, network type, RTT sample counts, loss, p50/p95 and pass/fail results in a sanitized report under `benchmarks/`. Label RTT separately from input latency.
- [ ] Update the compatibility matrix and [threat model](threat-model.md) with observed behavior, remaining risks and review outcome.

Loopback results alone leave M1 open. Begin HyperShare network integration only after M1 and the relevant native input tests pass.
