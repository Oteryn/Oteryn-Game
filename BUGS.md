# C04 spell casting

- With presentation capability 23 and the wire result `08 0a 10 06` (Rejected, ProtectionZone), the client should complete the cast exchange and make refusal feedback available. The replay returned `SessionError::ActorSpell(Malformed)` because the indexed cast exchange uses the legacy decoder, which rejects field 2. The detail-bearing replay was excluded from the test commit. See `crates/session/src/session_exchange.rs:441` and `crates/protocol-oteryn/src/actor_spell.rs:550`.
