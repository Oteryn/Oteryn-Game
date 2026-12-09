# C20d bugs

- `crates/gameplay/durability/src/durability/character_death.rs:362` — Expected the placement owner to refuse an occurrence without a death receipt and an older occurrence while a newer respawn is pending. Both calls returned `true` before the fix. Both PostgreSQL regressions passed with `4020607e99dae07bb76f6f48beab7cb98d55f850`.
