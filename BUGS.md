# Bugs found by coverage tests

## C04 spell casting

- With presentation capability 23 and the wire result `08 0a 10 06` (Rejected, ProtectionZone), the client should complete the cast exchange and show refusal feedback. It returned `SessionError::ActorSpell(Malformed)` because the legacy decoder rejected field 2. Fixed in `262535a9daa68a08b14f6df8203eaebb12da5140` at `crates/session/src/session_exchange.rs:443`.

- **NOT FIXED**. An indexed spell refused by a protection zone should return `Rejected` with `ProtectionZone` when capability 23 was selected. The dispatch result encodes only `Rejected` because it always uses the legacy result encoder at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:260`. A repair would change the refusal bytes emitted by the server, which is outside the authorized fixes.
