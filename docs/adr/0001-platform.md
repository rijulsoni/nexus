# 0001 · Keep permission checks separate from device access

Accepted for the feasibility phase.

The CLI formats results. The platform crate owns the native calls and returns a three-state result per permission. This keeps unimplemented checks distinguishable from missing grants and lets a future desktop UI reuse the queries.

The diagnostic must never request access or install event listeners. Put interactive tests in a separate executable so their effects require an explicit action. Revisit the result type when an adapter can report additional states such as a cancelled portal request.
