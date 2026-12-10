# Coverage fill fix package

## Package notes

Base commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` on `staging`.

### C16d Chameleon and Disintegrate runes

- Kept the Chameleon guard in `crates/gameplay/spell-rules/src/native_items.rs` so a unique map item cannot consume a rune or replace the caster's appearance. The PostgreSQL test `chameleon_refuses_a_unique_map_item_without_spending_or_changing_appearance` received `Committed` before the fix and passed with `TargetIllegal` after it.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. 12 PostgreSQL cases, 2 client recordings, and 10 existing spell-rules tests passed.
- Open findings. Direct owner replay rejects a committed utility rune after transport reopening. Oversized imported tiles fail before Disintegrate can visit the first 500 stacks. The client scene still draws the generic actor marker for a recorded Chameleon item look. See [defect ledger](#c16d-rune-findings).

### C17c Creature Illusion

- Kept finite outfit replacement in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs` so Creature Illusion can install its own outfit and expiry over a longer Chameleon effect. The PostgreSQL test `creature_illusion_prefers_first_registered_rat_and_replaces_chameleon_until_expiry_postgres` saw the Chameleon item look before the fix and the Rat outfit after it.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. Five new PostgreSQL cases, one existing PostgreSQL case, and four existing dispatch unit tests passed.
- Open finding. The privileged illusion override needs durable authority and schema support for a privileged group. See [defect ledger](#c17c-creature-illusion-findings).

### C18a Held spell targets

- Kept held-player resolution in `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs` so an aggressive target-or-direction cast can reach a legal held player. The PostgreSQL test `f_c18a_native_strike_harms_only_held_player_and_facing_strike_hits_the_rat` received `TargetIllegal` before the fix and passed with `Cast` with harm recorded against the selected target.
- Kept the floor check in `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs` so an off-floor target reaches the existing `TargetIllegal` disposition before sight calculation. The PostgreSQL test `f_c18a_held_target_on_another_floor_refuses_without_payment` received a generic command rejection before the fix and passed with the specific refusal with no payment.
- Reverted fixes and tests. None.
- Validation. All-targets check passed with dispatch PostgreSQL shard 13 of 13 after the unsharded attempt exceeded memory. Ten new PostgreSQL cases, one new client recording, nine existing crosshair PostgreSQL cases, and 19 existing dispatch unit tests passed.
- Open findings. None for this mechanic.

### C19b First-login starter inventory

- Kept the starter interpretation lookup before equipment setup in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs` so an incompatible root returns `RefusedStaleAuthority`. The PostgreSQL test `first_login_refuses_stale_authority_without_root_interpretation` received `RefusedUnavailable` before the fix and passed with `RefusedStaleAuthority` after it.
- Kept the matching handoff in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry/starter.rs` so starter initialization consumes the template decision from the earlier lookup. The same regression proves the combined change. The starter inventory cases exercise both the legacy and Newhaven paths.
- Dropped the incoming reclassification of interpretation read errors. That path keeps the public `RefusedUnavailable` outcome. The incoming regression covers a successful read with no compatible interpretation. It has no separate read-error case to drop.
- Validation. All-targets check passed with dispatch PostgreSQL shard 9 of 16. Seven new and six existing PostgreSQL cases passed.
- Open findings. None for this mechanic.

### Final validation

All 86 targeted tests passed. The PostgreSQL cases ran against local PostgreSQL 18.6. The four checkpoint commits were pushed in member order.

`cargo fmt --all` completed with no formatting changes. `cargo clippy --locked -p oteryn-gameplay-spell-rules -p oteryn-gameplay-dispatch -p oteryn-client -- -D warnings` passed.

All 12 C16d PostgreSQL rune cases passed with the shared source-room fixture. Both dispatch library bundle gates passed with the test module temporarily mounted in the C16d shard because the standard unit-shard build exceeded local memory. The regular test-module registration was restored before the tests ran.

### Dispatch PostgreSQL shard comparison

Both layouts passed the partition checker with zero duplicates. The table shows test source MB as reported by the checker. The staging comparison used `f0f2db01c9277b6d82d637c70cd818c876461706`.

| Layout | Shard | Package | Staging |
| --- | --- | ---: | ---: |
| 3 shards | 1 | 4.967 | 4.928 |
| 3 shards | 2 | 5.051 | 5.013 |
| 3 shards | 3 | 5.052 | 5.013 |
| 4 shards with separate units | 1 | 0.289 | 0.291 |
| 4 shards with separate units | 2 | 4.955 | 4.916 |
| 4 shards with separate units | 3 | 4.955 | 4.916 |
| 4 shards with separate units | 4 | 4.955 | 4.916 |

## Mechanics defect ledger

### C16d rune findings

- `crates/gameplay/spell-rules/src/native_items.rs:147` — Chameleon targeting a unique map item returned `Committed` with a rune debit. The expected result is `TargetIllegal` with the original charge and appearance. Fix commit `74744c01214c33dfffcd3635c4ba2d7afd3b6911`.
- `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge/replay.rs:60` — Direct owner replay after the transport reopened returned `Rejected` for an original committed utility rune command. The expected retained result was `Committed` with one debit. A trial change to retain the original USE binding did not resolve the rejection. NOT FIXED pending diagnosis. The tests exercise duplicate wire replay and the retained control-loss reconciliation path.
- `crates/gameplay/dispatch/src/gameplay_transport/native_world_item_cast.rs:314` — An oversized imported test tile with 501 stacks was refused as `Rejected`. The Crystal reference visits the first 500 stacks and removes only eligible items. NOT FIXED. The normal ground owner caps tiles at 64 roots in `crates/gameplay/durability/src/durability/ground_cell_limit.rs:30`. The dispatch test checks exact deletions and protected survivors on a full supported tile.
- `apps/client/src/features/0006-world-spatial-entities/cache.rs:148` — The recorded Chameleon item look resolved correctly in the session, but the scene rendered the same pixels as its generic actor marker. The expected rendering was the item sprite, followed by restoration of the original outfit. NOT FIXED because the renderer is owned by the separate 0006 spatial-entities mechanic. The failing pixel comparison is preserved in the branch history at `431924c45`.

### C17c Creature Illusion findings

- **NOT FIXED — privileged illusion override.** Crystal 201189f8 `data/scripts/spells/support/creature_illusion.lua:6` allows a caster with `CanIllusionAll` to use an otherwise forbidden monster outfit. Oteryn's dispatch checks the flag in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:514`, but `crates/gameplay/durability/src/durability/spell_familiar_group.rs:97` accepts only the canonical ordinary group, whose enabled flag set is empty. `apps/game-server/migrations/0043_spell_familiar_group.sql:8` and `:19` constrain both durable records to group 1. A positive override requires a privileged group authority and a schema change, so the allowed-override case cannot be reached from the current dispatch fixture.

- **Fixed in `ef1aa8d8f846755a37a77afd46a8d90788781b0e` — Creature Illusion lost to a longer finite outfit.** The cast called the generic outfit application at `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:575`. Its duration comparison at `crates/gameplay/foundation/src/foundation/condition.rs:1444` left the 200-second Chameleon appearance active. The PostgreSQL case received `Cast` and observed `Item { definition_ref: 10160 }` where it expected `Outfit { look_type: 21, colours: [0, 0, 0, 0], addons: 0 }`. Creature Illusion now clears the finite outfit before applying the new 180-second condition.

### C18a defects

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:458` — A held opponent on another floor should return `TargetIllegal`. It returned `Rejected` after entering the same-floor sight calculation. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.
- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:97` — An explicit Flame Strike against a legal held player should cast and record harm. Target resolution excluded the player and returned `TargetIllegal`. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.

### C19b defects found during coverage

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:232` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected `RefusedStaleAuthority` when no compatible starter interpretation exists. Equipment setup returned `RefusedUnavailable` before first entry could classify the stale interpretation. Fixed in `234758ecbd0276374038897fdb4a50ad15cb6fdd`.
