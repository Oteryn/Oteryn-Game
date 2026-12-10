# Fix package

Base commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` on `staging`.

## C16d Chameleon and Disintegrate runes

- Kept the Chameleon guard in `crates/gameplay/spell-rules/src/native_items.rs` so a unique map item cannot consume a rune or replace the caster's appearance. The PostgreSQL test `chameleon_refuses_a_unique_map_item_without_spending_or_changing_appearance` received `Committed` before the fix and passed with `TargetIllegal` after it.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. 12 PostgreSQL cases, 2 client recordings, and 10 existing spell-rules tests passed.
- Open findings. Direct owner replay rejects a committed utility rune after transport reopening. Oversized imported tiles fail before Disintegrate can visit the first 500 stacks. The client scene still draws the generic actor marker for a recorded Chameleon item look. See [BUGS.md](BUGS.md#c16d-rune-findings).

## C17c Creature Illusion

- Kept finite outfit replacement in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs` so Creature Illusion can install its own outfit and expiry over a longer Chameleon effect. The PostgreSQL test `creature_illusion_prefers_first_registered_rat_and_replaces_chameleon_until_expiry_postgres` saw the Chameleon item look before the fix and the Rat outfit after it.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. Five new PostgreSQL cases, one existing PostgreSQL case, and four existing dispatch unit tests passed.
- Open finding. The privileged illusion override needs durable authority and schema support for a privileged group. See [BUGS.md](BUGS.md#c17c-creature-illusion).

## C18a Held spell targets

- Kept held-player resolution in `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs` so an aggressive target-or-direction cast can reach a legal held player. The PostgreSQL test `f_c18a_native_strike_harms_only_held_player_and_facing_strike_hits_the_rat` received `TargetIllegal` before the fix and passed with `Cast` with harm recorded against the selected target.
- Kept the floor check in `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs` so an off-floor target reaches the existing `TargetIllegal` disposition before sight calculation. The PostgreSQL test `f_c18a_held_target_on_another_floor_refuses_without_payment` received a generic command rejection before the fix and passed with the specific refusal with no payment.
- Reverted fixes and tests. None.
- Validation. All-targets check passed with dispatch PostgreSQL shard 13 of 13 after the unsharded attempt exceeded memory. Ten new PostgreSQL cases, one new client recording, nine existing crosshair PostgreSQL cases, and 19 existing dispatch unit tests passed.
- Open findings. None for this mechanic.

## C19b First-login starter inventory

- Kept the starter interpretation lookup before equipment setup in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs` so an incompatible root returns `RefusedStaleAuthority`. The PostgreSQL test `first_login_refuses_stale_authority_without_root_interpretation` received `RefusedUnavailable` before the fix and passed with `RefusedStaleAuthority` after it.
- Kept the matching handoff in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry/starter.rs` so starter initialization consumes the template decision from the earlier lookup. The same regression proves the combined change. The starter inventory cases exercise both the legacy and Newhaven paths.
- Dropped the incoming reclassification of interpretation read errors. That path keeps the public `RefusedUnavailable` outcome. The incoming regression covers a successful read with no compatible interpretation. It has no separate read-error case to drop.
- Validation. All-targets check passed with dispatch PostgreSQL shard 9 of 16. Seven new and six existing PostgreSQL cases passed.
- Open findings. None for this mechanic.

## Final validation

All 86 targeted tests passed. The PostgreSQL cases ran against local PostgreSQL 18.6. The four checkpoint commits were pushed in member order.

`cargo fmt --all` completed with no formatting changes. `cargo clippy --locked -p oteryn-gameplay-spell-rules -p oteryn-gameplay-dispatch -p oteryn-client -- -D warnings` passed.
