# C16b Paralyze rune

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:922` — Expected `TargetIllegal` with no charge or receipt for a creature immune to paralysis. The admitted entity-target USE returned `Committed`. Fix `550ff6278e5c341642a4997208007e9ff0b91b01`.
  Before the fix the PostgreSQL case failed with `left: Committed` and `right: TargetIllegal`. After the fix it printed `POSTGRES_CASE_COMPLETED paralyze_refuses_an_immune_creature_without_spending_a_charge`.
