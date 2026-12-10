# Coverage fill fix package

## Package notes

Base commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` on `staging`.

### C16d Chameleon and Disintegrate runes

- Chameleon copies a movable unique map item and spends one rune charge. Review round 1 replaced the package’s earlier unique-item refusal with Crystal’s type-movability rule.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. 12 PostgreSQL cases, 2 client recordings, and 10 existing spell-rules tests passed.
- Open findings. Oversized imported tiles fail before Disintegrate can visit the first 500 stacks. The client scene still draws the generic actor marker for a recorded Chameleon item look. See [defect ledger](#c16d-rune-findings).

### C17c Creature Illusion

- Creature Illusion keeps the original deadline of a longer active Chameleon outfit. Review round 1 restored the shared outfit-slot duration rule.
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

- Review round 1 superseded `74744c01214c33dfffcd3635c4ba2d7afd3b6911`. The guard incorrectly applied unique map ownership to Chameleon’s type-movability check.
- Review round 1 fixed lost-ack replay through authenticated reconnect. `native_combat_cast.rs:3254` completes the exact original ingress reservation after validating the durable commit. Before the fix, resume returned `Rejected`. Both rune cases now observe `DuplicateReplay / Committed` and the same durable debit and world state.
- `crates/gameplay/dispatch/src/gameplay_transport/native_world_item_cast.rs:314` — An oversized imported test tile with 501 stacks was refused as `Rejected`. The Crystal reference visits the first 500 stacks and removes only eligible items. NOT FIXED. The normal ground owner caps tiles at 64 roots in `crates/gameplay/durability/src/durability/ground_cell_limit.rs:30`. The dispatch test checks exact deletions and protected survivors on a full supported tile.
- `apps/client/src/features/0006-world-spatial-entities/cache.rs:148` — The recorded Chameleon item look resolved correctly in the session, but the scene rendered the same pixels as its generic actor marker. The expected rendering was the item sprite, followed by restoration of the original outfit. NOT FIXED because the renderer is owned by the separate 0006 spatial-entities mechanic. The failing pixel comparison is preserved in the branch history at `431924c45`.

### C17c Creature Illusion findings

- **NOT FIXED — privileged illusion override.** Crystal 201189f8 `data/scripts/spells/support/creature_illusion.lua:6` allows a caster with `CanIllusionAll` to use an otherwise forbidden monster outfit. Oteryn's dispatch checks the flag in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:514`, but `crates/gameplay/durability/src/durability/spell_familiar_group.rs:97` accepts only the canonical ordinary group, whose enabled flag set is empty. `apps/game-server/migrations/0043_spell_familiar_group.sql:8` and `:19` constrain both durable records to group 1. A positive override requires a privileged group authority and a schema change, so the allowed-override case cannot be reached from the current dispatch fixture.

- Review round 1 superseded `ef1aa8d8f846755a37a77afd46a8d90788781b0e`. Crystal uses the same condition slot for both temporary outfits and keeps the one with the longer time remaining.

### C18a defects

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:458` — A held opponent on another floor should return `TargetIllegal`. It returned `Rejected` after entering the same-floor sight calculation. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.
- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:97` — An explicit Flame Strike against a legal held player should cast and record harm. Target resolution excluded the player and returned `TargetIllegal`. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.

### C19b defects found during coverage

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:232` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected `RefusedStaleAuthority` when no compatible starter interpretation exists. Equipment setup returned `RefusedUnavailable` before first entry could classify the stale interpretation. Fixed in `234758ecbd0276374038897fdb4a50ad15cb6fdd`.

## PR 3938 review round 1

- Chameleon. The ground operand passes the unique tag from the exact map receipt in `native_world_item_cast.rs:313` to `native_items.rs:147`. Crystal resolves the live registered UID and checks `isPushable()`. The unique-item regression failed with `TargetIllegal` before reinstating the type-movability rule and committed with the exact one-charge debit afterwards. [Crystal UID lookup](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/scripts/script_environment.cpp#L101-L112) · [Crystal movability check](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/functions/core/game/global_functions.cpp#L163-L168)
- Creature Illusion. The cast cleared the existing outfit immediately before applying the new one in `parameter_cast.rs:575`. Crystal accepts the cast while the shared condition slot retains the longer active outfit and its deadline. The old case showed Rat after the cast. The corrected case keeps the Chameleon appearance until its original expiry, then proves a subsequent Rat cast installs and expires normally. [Crystal duration rule](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/creatures/combat/condition.cpp#L436-L453)
- Disintegrate corpse coverage. The original fabricated receipt omitted the proof used by `spell_item_transaction.rs:1686`. A claimant-based exemption is absent from the Crystal rune. Its exclusions are specific corpse item IDs, unique and action tags, and type movability. The test mints both a protected human corpse and an eligible monster corpse, marks the same other claimant on both, and adds an eligible item stack. The audited corpse triggered `RequirementNotMet` before the source-tag read accepted its proven origin. The corrected cast removes the ordinary corpse and the loose stack, preserves the human corpse, and debits once. [Crystal Disintegrate](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/scripts/runes/desintegrate_rune.lua#L3-L21)
- Held-target coverage. The prior protected tile also had a floor change, which `ordinary_combat/prepare.rs:742` excludes independently. The new protected tile is clear and adjacent. Bypassing that guard changed the reply from `TargetIllegal` to `Cast`. The previous visibility target also exceeded Scorch’s reach, so the updated test checks the held-target resolver before asserting the wire refusal and unchanged mana.
- Lost acknowledgement. The earlier test checked already committed rows while the new stream was refused by `connection/serve/setup.rs:456`. The strengthened test requires settlement of the exact pending ingress command and replay through authenticated resume. Both PostgreSQL cases passed through a new generation and replayed the original committed result.
- Timing. The old Creature Illusion cooldown used the live clock from `monk_save.rs:41`, and training used live rates from `mana_training.rs:51`. These cases now use fixed owner or event clocks. The PvP fixtures use the existing frozen PostgreSQL clock beyond both admission deadlines. The historical timestamps stay consistent with the evidence restored in `fresh_admission/commit.rs`.
- Teardown. Assertion panics and ordinary scenario errors could skip the explicit cleanup in `character_revision_sequencer_postgres_cases.rs:522`. The harness drops the assertion-bearing future before teardown and preserves the original error or panic.
- P2 backlog. The review reported no P2 findings.

The shard limits are measured against the reviewed package at `0b8cfad80`. Both layouts account for 4,336 tests without duplicates.

| Layout | Shard | Reviewed package (MB) | Review round 1 (MB) |
| --- | ---: | ---: | ---: |
| 3 shards | 1 | 4.967 | 4.969 |
| 3 shards | 2 | 5.051 | 5.057 |
| 3 shards | 3 | 5.052 | 5.057 |
| 4 shards with separate units | 1 | 0.289 | 0.292 |
| 4 shards with separate units | 2 | 4.955 | 4.959 |
| 4 shards with separate units | 3 | 4.955 | 4.960 |
| 4 shards with separate units | 4 | 4.955 | 4.959 |

The focused dispatch lib run passed 34 PostgreSQL cases across the four mechanics and both bundle gates. It used a temporary test mount with the four affected modules and the unchanged bundle-gate tests to fit the workspace memory limit. The named PostgreSQL completion records confirmed the live database route. The before-and-after fixture inventory showed no new databases or recovery directories left by the run. Earlier intentional red runs with the revised teardown also left no new fixture databases.
