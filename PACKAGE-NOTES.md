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
