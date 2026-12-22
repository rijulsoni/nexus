# V1 diagnostic exchange

The experimental ALPN is `nexus-diagnostics/1`. The client opens one bidirectional QUIC stream after mutual TLS authentication. No early data is used.

Each message starts with a four-byte unsigned big-endian payload length. Reject zero or more than 65,536 bytes before allocating the payload. Read exactly that many bytes and decode one protobuf Envelope. The Rust definitions in `crates/nexus-protocol/src/lib.rs` are authoritative.

| Tag | Type | Meaning |
| --- | --- | --- |
| 1 | uint32 | Version 1 |
| 2 | enum | Hello 1, HelloAck 2, Ping 3, Pong 4 |
| 3 | uint64 | Sequence starting at 1 |
| 4 | bytes | 16 random bytes chosen by the client per session |
| 5 | bool | Diagnostic capability, required true |

Hello and HelloAck share sequence 1. Each Ping increments the sequence and its Pong echoes the same value. Only one request is outstanding. A session ID associates messages with an exchange. The TLS layer authenticates peers.

The loopback harness stops after 100 complete ping pairs or fails on timeout, truncation, authentication failure or any unexpected message. It excludes setup and Hello from the RTT samples. The nearest-rank percentiles are the 50th and 95th sorted samples. Failed runs report an error instead of partial percentiles.
