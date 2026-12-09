# Mechanic defects

## W01c defects found by PostgreSQL wire replay

- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell.rs:510` — A settled Hunter arrow should publish one projectile (client ID 3) and one HP delta. The connection published one HP delta and zero presentation batches. Fix `6c915e7e285b12646424f40ea18e44c48c9085d3`.
- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/source_items.rs:83` — A committed Fire Elemental field should invalidate the existing ground projection so the connection can publish the field. The source Item owner confirmed the durable occurrence. The connection published zero field map deltas. Fix `d09af49e1d878c421cf17668161581b0c3dae0d4`.

## W10

- `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs:68` rejected an unlocked level 2 selection inside the admitted Primal Instance. Expected an accepted `[2, 2]` reply and a durable selection of 2. The Channel-only comparison returned `Rejected` with an empty payload because an Instance binding has no Channel ID. Fixed in `0d08a99514cc2bef3b712052b9830feab6542d7c`.

## W13

- FIXED W13 `crates/gameplay/dispatch/src/gameplay_transport/daily_boost.rs:123`. A served query with empty candidate pools should return an empty rejection. It returned Accepted with the cached epoch 0 selection. Fix commit `9805ac8ea846ff2e7134a411cc96aa354cea2fb7`.

## W15b

- **Open product decision.** The branch proposed returning `Rejected` with zero mints when an entry chest is used with an open trade and room in the backpack. The staging behavior returned `Committed`. The package excludes `0a98226fae1908aea32e46e866093ca17cb243da` because refusing the claim would change the accepted trade cancellation rule for issued backpack mutations. [PLAYER-TRADE-0 §4](docs/architecture/reviews/OTERYN_GAME_PLAYER_TRADE0_DIRECT_PLAYER_TRADE_DECISION_2026-09-30.md#4-trade-session-trade-1-runtime)
