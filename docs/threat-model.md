# Initial threat model

The diagnostic reads local permission flags and prints to stdout. It must avoid device identifiers, input contents, clipboard reads and screen pixels. It has no telemetry.

The discovery responder answers a random challenge over UDP and advertises through mDNS. Its name, address and response are untrusted. The response never grants a session. Pairing authenticates the peer independently.

The `identity init` command creates a certificate and private key in the macOS Keychain. The CLI prints only the SHA-256 certificate fingerprint. Authenticated diagnostic sessions use that identity. Certificate files contain public data and must be checked against the full fingerprint through an independent channel before importing. Credential replacement, recovery and cross-platform storage still need a security review.

The loopback command creates a separate temporary trust store per endpoint in memory. Each store contains only the expected peer certificate. Both endpoints bind to IPv4 loopback. A ten-second deadline bounds the entire exchange. This preconfigured trust does not address discovery or consent on a LAN.

Pairing runs over QUIC with mutual TLS 1.3. Each side pins the full SHA-256 fingerprint its user entered and checks that the peer holds the matching private key before anyone is prompted. Approvals travel on that connection, so another device cannot supply them. Failed handshakes do not end a waiting listener. An attacker on the network path can still block pairing. If the connection drops during the final confirmation, one side may keep trust that the other rolled back; sessions then fail because both sides must trust each other. The scheme depends on users exchanging fingerprints through a trusted channel and has had no independent review.

The desktop WebView loads bundled content under a strict CSP and may call only the commands defined in `apps/desktop/src-tauri/src/main.rs`. It never receives the private key. Names and addresses for trusted peers are local labels and carry no authority.

Before connecting two machines, test these failure cases.

| Threat | Required behavior |
| --- | --- |
| Nearby device copies a trusted name | Discovery grants no privileges. Verify identity and require approval on both devices. |
| Trusted device requests a different feature | Check each grant locally and reject unapproved actions. |
| Peer goes offline during a key press | Expire ownership, release held input and restore local control. |
| Old input arrives after a handoff | Reject stale session and ownership identifiers. |
| User locks the screen or revokes access | Stop the affected session and require fresh approval. |

These are design requirements. No remote input code exists yet.
