# Feasibility log

Local baseline on 2026-12-22 with Apple M2, 16 GiB RAM, macOS 27.3 arm64, Command Line Tools SDK 27.3 and Rust 1.100.1. GStreamer inspection utility absent from PATH.

| Environment | Observed | Remaining |
| --- | --- | --- |
| Local Mac | Build and lint passed. Local QUIC loopback and two-process diagnostic sessions passed, including a server-side revocation check. CoreGraphics reported no grant for listening, posting or screen capture. | Verify physical input, then evaluate authorized OS event delivery separately. |
| Windows | No hardware run | Inventory SDK and run adapter tests. |
| Linux | No hardware run | Record compositor and verify portal behavior. |

No platform has passed the full input, capture, codec, virtual device or packaging gates. CI is configured separately from real-device verification.

## Next experiments

1. NEX-003. Local AppKit window implemented. Synthetic tests passed for idle state, repeat suppression, key and button release, Escape, restart and simulated loss of focus. Real hardware handoff remains unverified.
2. NEX-004. With consent, preview a chosen screen locally and record frame timing without saving images. Measure encoding separately.
3. NEX-005. Track display, camera and microphone feasibility independently. Record installation requirements and verify clean removal before claiming support.
