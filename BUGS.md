# Bugs found by coverage tests

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:112` — Intense Healing rune 3152 with an explicit self entity should heal an eligible caster and return `RequirementNotMet` when level or magic level is too low. Spell preparation returned `TargetIllegal` for the caster in both cases. Fixed in `4507ee977b04ad64b6b2c2f2a7df7e6232a3b273`.
