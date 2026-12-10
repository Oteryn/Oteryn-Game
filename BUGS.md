# Mechanics defect ledger

## C16d rune findings

- `crates/gameplay/spell-rules/src/native_items.rs:147` — Chameleon targeting a unique map item returned `Committed` with a rune debit. The expected result is `TargetIllegal` with the original charge and appearance. Fix commit `74744c01214c33dfffcd3635c4ba2d7afd3b6911`.
- `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge/replay.rs:60` — Direct owner replay after the transport reopened returned `Rejected` for an original committed utility rune command. The expected retained result was `Committed` with one debit. A trial change to retain the original USE binding did not resolve the rejection. NOT FIXED pending diagnosis. The tests exercise duplicate wire replay and the retained control-loss reconciliation path.
- `crates/gameplay/dispatch/src/gameplay_transport/native_world_item_cast.rs:314` — An oversized imported test tile with 501 stacks was refused as `Rejected`. The Crystal reference visits the first 500 stacks and removes only eligible items. NOT FIXED. The normal ground owner caps tiles at 64 roots in `crates/gameplay/durability/src/durability/ground_cell_limit.rs:30`. The dispatch test checks exact deletions and protected survivors on a full supported tile.
- `apps/client/src/features/0006-world-spatial-entities/cache.rs:148` — The recorded Chameleon item look resolved correctly in the session, but the scene rendered the same pixels as its generic actor marker. The expected rendering was the item sprite, followed by restoration of the original outfit. NOT FIXED because the renderer is owned by the separate 0006 spatial-entities mechanic. The failing pixel comparison is preserved in the branch history at `431924c45`.

## C17c Creature Illusion

- **NOT FIXED — privileged illusion override.** Crystal 201189f8 `data/scripts/spells/support/creature_illusion.lua:6` allows a caster with `CanIllusionAll` to use an otherwise forbidden monster outfit. Oteryn's dispatch checks the flag in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:514`, but `crates/gameplay/durability/src/durability/spell_familiar_group.rs:97` accepts only the canonical ordinary group, whose enabled flag set is empty. `apps/game-server/migrations/0043_spell_familiar_group.sql:8` and `:19` constrain both durable records to group 1. A positive override requires a privileged group authority and a schema change, so the allowed-override case cannot be reached from the current dispatch fixture.

- **Fixed in `ef1aa8d8f846755a37a77afd46a8d90788781b0e` — Creature Illusion lost to a longer finite outfit.** The cast called the generic outfit application at `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:575`. Its duration comparison at `crates/gameplay/foundation/src/foundation/condition.rs:1444` left the 200-second Chameleon appearance active. The PostgreSQL case received `Cast` and observed `Item { definition_ref: 10160 }` where it expected `Outfit { look_type: 21, colours: [0, 0, 0, 0], addons: 0 }`. Creature Illusion now clears the finite outfit before applying the new 180-second condition.

## C18a defects

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:458` — A held opponent on another floor should return `TargetIllegal`. It returned `Rejected` after entering the same-floor sight calculation. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.
- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:97` — An explicit Flame Strike against a legal held player should cast and record harm. Target resolution excluded the player and returned `TargetIllegal`. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.

## C19b defects found during coverage

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:232` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected `RefusedStaleAuthority` when no compatible starter interpretation exists. Equipment setup returned `RefusedUnavailable` before first entry could classify the stale interpretation. Fixed in `234758ecbd0276374038897fdb4a50ad15cb6fdd`.
