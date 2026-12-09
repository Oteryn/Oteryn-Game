# I17b

- `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:326` returned `Rejected` for a revoked managed bag with fallback enabled and space in the main backpack. Expected `Moved` with the worn item placed exactly once in the main backpack. Fixed in `6329cd25857a3ef1c364c96dc313d0dff8b4aadd`.
