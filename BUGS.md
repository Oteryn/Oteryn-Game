# C13

- `crates/gameplay/spell/src/spell/companion_lifecycle.rs:489` expected a named Rat cast to select the first active registration, create one owned Rat, and charge 200 mana. The two active Rat registrations made the generic name lookup ambiguous, and the live route returned `TargetIllegal`. Fix commit `48e944eed9d9c9f60d6c73aea973352cc75a76d5`.
- `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs:440` expected the named summon teleport effect to qualify before settlement. The cast returned `Rejected` because the effect resolved to `UnqualifiedSource`, even after the Rat name resolved. Fix commit `497a5af454f1d03a1f904dbc564b92b4bf671f95`.
