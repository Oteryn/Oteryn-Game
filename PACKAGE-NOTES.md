# Fix package

Base commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` on `staging`.

## C16d Chameleon and Disintegrate runes

- Kept the Chameleon guard in `crates/gameplay/spell-rules/src/native_items.rs` so a unique map item cannot consume a rune or replace the caster's appearance. The PostgreSQL test `chameleon_refuses_a_unique_map_item_without_spending_or_changing_appearance` received `Committed` before the fix and passed with `TargetIllegal` after it.
- Reverted fixes and tests. None.
- Validation. All-targets check passed. 12 PostgreSQL cases, 2 client recordings, and 10 existing spell-rules tests passed.
- Open findings. Direct owner replay rejects a committed utility rune after transport reopening. Oversized imported tiles fail before Disintegrate can visit the first 500 stacks. The client scene still draws the generic actor marker for a recorded Chameleon item look. See [BUGS.md](BUGS.md#c16d-rune-findings).
