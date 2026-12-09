# Bugs found by coverage tests

## C04 spell casting

- With presentation capability 23 and the wire result `08 0a 10 06` (Rejected, ProtectionZone), the client should complete the cast exchange and show refusal feedback. It returned `SessionError::ActorSpell(Malformed)` because the legacy decoder rejected field 2. Fixed in `262535a9daa68a08b14f6df8203eaebb12da5140` at `crates/session/src/session_exchange.rs:443`.

- **NOT FIXED**. An indexed spell refused by a protection zone should return `Rejected` with `ProtectionZone` when capability 23 was selected. The dispatch result encodes only `Rejected` because it always uses the legacy result encoder at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:260`. A repair would change the refusal bytes emitted by the server, which is outside the authorized fixes.

## C05 production defects

- `crates/gameplay/spell/src/spell/find_person_execution.rs:210` at the base misread native floor -6 relative to caster floor -7. Expected “Fixture Watcher is above you.” Actual “Fixture Watcher is below you.” Fix commit `1de4b3f8214a24ab2ff13caae3bd159a7ed45249`. The real PostgreSQL parity case passed after the fix.

## C06 Runes and conjuring

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:112` — Intense Healing rune 3152 with an explicit self entity should heal an eligible caster and return `RequirementNotMet` when level or magic level is too low. Spell preparation returned `TargetIllegal` for the caster in both cases. Fixed in `4507ee977b04ad64b6b2c2f2a7df7e6232a3b273`.
