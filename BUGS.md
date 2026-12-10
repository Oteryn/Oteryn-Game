# Bugs found by coverage tests

## C04 spell casting

- With presentation capability 23 and the wire result `08 0a 10 06` (Rejected, ProtectionZone), the client should complete the cast exchange and show refusal feedback. It returned `SessionError::ActorSpell(Malformed)` because the legacy decoder rejected field 2. Fixed in `262535a9daa68a08b14f6df8203eaebb12da5140` at `crates/session/src/session_exchange.rs:443`.

- **NOT FIXED**. An indexed spell refused by a protection zone should return `Rejected` with `ProtectionZone` when capability 23 was selected. The dispatch result encodes only `Rejected` because it always uses the legacy result encoder at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:260`. A repair would change the refusal bytes emitted by the server, which is outside the authorized fixes.

## C05 production defects

- `crates/gameplay/spell/src/spell/find_person_execution.rs:210` at the base misread native floor -6 relative to caster floor -7. Expected “Fixture Watcher is above you.” Actual “Fixture Watcher is below you.” Fix commit `1de4b3f8214a24ab2ff13caae3bd159a7ed45249`. The real PostgreSQL parity case passed after the fix.

## C06 Runes and conjuring

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:112` — Intense Healing rune 3152 with an explicit self entity should heal an eligible caster and return `RequirementNotMet` when level or magic level is too low. Spell preparation returned `TargetIllegal` for the caster in both cases. Fixed in `4507ee977b04ad64b6b2c2f2a7df7e6232a3b273`.

## C13

- `crates/gameplay/spell/src/spell/companion_lifecycle.rs:489` expected a named Rat cast to select the first active registration, create one owned Rat, and charge 200 mana. The two active Rat registrations made the generic name lookup ambiguous, and the live route returned `TargetIllegal`. Fix commit `48e944eed9d9c9f60d6c73aea973352cc75a76d5`. The final PostgreSQL case confirmed one owned Rat, one acquisition receipt, and one 200-mana debit.
- `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs:440` expected the named summon teleport effect to qualify before settlement. The cast returned `Rejected` because the effect resolved to `UnqualifiedSource`, even after the Rat name resolved. Fix commit `497a5af454f1d03a1f904dbc564b92b4bf671f95`. The same case reached `Cast` with the cue restored.
- NOT FIXED `crates/protocol-oteryn/src/world_spatial_entities.rs:168` expected authoritative frames to identify which visible familiar belongs to the casting player. They carry entity identity, generation, and appearance, with no master identity or cast correlation. Two indistinguishable simultaneous appearances cannot be attributed from those frames. A fix requires a wire change.

## C16b Paralyze rune

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:922` — Expected `TargetIllegal` with no charge or receipt for a creature immune to paralysis. The admitted entity-target USE returned `Committed`. Fix `550ff6278e5c341642a4997208007e9ff0b91b01`.
  Before the fix the PostgreSQL case failed with `left: Committed` and `right: TargetIllegal`. After the fix it printed `POSTGRES_CASE_COMPLETED paralyze_refuses_an_immune_creature_without_spending_a_charge`.

## C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The capture loop forwards only sounds. Fix commit `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Temporarily suppressing only the C16c visual with presentation negotiated reproduced `Error: "deadline has elapsed"`. The published effect passed the exact effect and position assertions and produced the captured wire payload.

- **Open.** Convince Creature with 199 of the Rat’s required 200 mana returns `TargetIllegal`. The member's `RequirementNotMet` fix and its one-mana-short test were reverted because the fix adds a variant to the public `CompanionExecutionError` enum.
