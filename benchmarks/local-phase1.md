# Phase 1 local test record

One Apple M2 Mac running macOS 27.3 and Rust 1.100.1. Local IPv4 loopback. These are diagnostic application round trips, not network or input latency claims.

| Check | Observation |
| --- | --- |
| Protobuf and session checks | Workspace tests passed, including malformed frames, version mismatch and sequence replay. |
| QUIC certificate rejection | Wrong client and server certificates failed in automated tests. |
| mDNS | Listener appeared at a local interface address and manual UDP challenge probe responded. |
| Keychain | `identity init` and `identity show` returned the same fingerprint. |
| Trust import | Public certificate matched the supplied full fingerprint before storage. |
| Persistent diagnostic session | Separate local processes completed 100 pings, p50 0.190 ms, p95 0.232 ms. |
| Server-side revoke | A repeat request failed after removing the server trust record while its listener remained running. |
| Watch/reconnect | Two consecutive 100-ping sessions succeeded before an interrupt, then the command exited. |

The persistent process tests used the same Mac identity on both sides. They exercise code paths but do not prove peer-to-peer security with two distinct physical identities. No real LAN, packet-loss or network interruption exercise has run. Timing results are single runs and cannot support a performance claim.
