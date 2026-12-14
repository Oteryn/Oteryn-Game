# Coverage fill packages

## PR #3935

Base staging commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d`.

### f-w01c

- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell.rs` publishes the Hunter arrow through the existing missile presentation path once the cast settles. `w01c_client_replays_hunter_arrow_and_health_in_original_wire_order_once` failed on PostgreSQL 18.6 with one health delta and no presentation batch when the fix was removed.
- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/source_items.rs` refreshes the current ground projection after a successful or reconciled source-item receipt. `w01c_client_replays_one_fire_elemental_field_and_exact_health` failed on PostgreSQL 18.6 with no field map delta when the fix was removed.

Both regression tests passed with their fixes restored. The Hunter case encountered a transient `HolderBusy(HolderBusy(()))` in the sequential batch and passed on an isolated PostgreSQL rerun. No W01c production changes or tests were reverted.

Validation passed for 11 new PostgreSQL cases, 10 existing PostgreSQL monster attack cases and three existing physical-spell unit tests. The full all-target Cargo check passed. The three unit tests ran with a local test-only shard guard adjustment to fit the compiler memory budget. The package retains the original guard.

#### Defect record

- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell.rs:510` — A settled Hunter arrow should publish one projectile (client ID 3) and one HP delta. The connection published one HP delta and zero presentation batches. Fix `6c915e7e285b12646424f40ea18e44c48c9085d3`.
- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/source_items.rs:83` — A committed Fire Elemental field should invalidate the existing ground projection so the connection can publish the field. The source Item owner confirmed the durable occurrence. The connection published zero field map deltas. Fix `d09af49e1d878c421cf17668161581b0c3dae0d4`.

### f-w10

- `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs` accepts Hazard selection in the admitted Primal Instance by applying the Channel-ID comparison only to Channel bindings. The world, runtime scope, ownership and session fences still apply. Both `f_w10_primal_client_lever_selection_and_return_match_postgres` and `f_w10_primal_lost_lever_ack_recovers_the_same_run_and_fences_stale_selection` returned `(Rejected, [], None)` before the fix and `(Accepted, [2, 2], None)` after it.

No W10 production changes or tests were reverted. The all-target Cargo check passed. Five new cases and three existing Hazard cases passed, using PostgreSQL for database cases.

#### Defect record

- `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs:68` rejected an unlocked level 2 selection inside the admitted Primal Instance. Expected an accepted `[2, 2]` reply and a durable selection of 2. The Channel-only comparison returned `Rejected` with an empty payload because an Instance binding has no Channel ID. Fixed in `0d08a99514cc2bef3b712052b9830feab6542d7c`.

### f-w13

- `crates/gameplay/dispatch/src/gameplay_transport/daily_boost.rs` rejects a query when the current content supplies no candidate pools, so a cached boost cannot be returned as current. `f_w13_query_without_candidate_pools_refuses_cached_boost` received the cached epoch-zero boost with `Accepted` before the fix and an empty `Rejected` reply with the fix.

No W13 production changes or tests were reverted. The existing client/server daily boost fixture rejected its first command on the prior production code too. Its setup now binds the current actor lease before dispatch, and the existing assertions pass unchanged. Both crates passed their all-target Cargo check. Seven new dispatch cases, three existing daily boost cases and one new client replay passed.

#### Defect record

- FIXED W13 `crates/gameplay/dispatch/src/gameplay_transport/daily_boost.rs:123`. A served query with empty candidate pools should return an empty rejection. It returned Accepted with the cached epoch 0 selection. Fix commit `9805ac8ea846ff2e7134a411cc96aa354cea2fb7`.

### f-w15b

- Reverted the entry-chest trade refusal in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs` and removed its dedicated `active_player_trade_blocks_chest_claim` test and fixture setup. The test observed `Committed` with an offered trade under the staging behavior. PLAYER-TRADE-0 §4 specifies that issuing a backpack mutation, including a reward mint, cancels a trade before transfer. The refusal would change that public contract. [Accepted trade decision](../../architecture/reviews/OTERYN_GAME_PLAYER_TRADE0_DIRECT_PLAYER_TRADE_DECISION_2026-09-30.md#4-trade-session-trade-1-runtime)

Both catalogue fixtures initially failed with `StartNotEnterable`. The fixture uses Alawar’s east approach and selects an enterable neighbor for Ornamented Shield after booting the retained map. Its exact reward assertions are unchanged. The client replay fixtures now negotiate the required ITEM_USE_V1 capability, load the admitted map, and wait for the inventory projection before clicking. Both crates passed the all-target Cargo check. Twelve retained dispatch cases, four existing chest cases and two new client replay cases passed.

#### Defect record

- **Open product decision.** The branch proposed returning `Rejected` with zero mints when an entry chest is used with an open trade and room in the backpack. The staging behavior returned `Committed`. The package excludes `0a98226fae1908aea32e46e866093ca17cb243da` because refusing the claim would change the accepted trade cancellation rule for issued backpack mutations. [PLAYER-TRADE-0 §4](../../architecture/reviews/OTERYN_GAME_PLAYER_TRADE0_DIRECT_PLAYER_TRADE_DECISION_2026-09-30.md#4-trade-session-trade-1-runtime)

### Initial package validation

- `cargo fmt --all` and `cargo fmt --all --check` completed.
- Strict all-target Clippy passed for `oteryn-gameplay-dispatch` and `oteryn-client`.

### PR #3935 review repair

- W01c captures the Hunter projectile while the caster is live and publishes it after the cast lands. The lethal reflection case killed the Hunter and recorded a health update and a map delta with the old code. The repair delivered exactly one missile through the same connection.
- The Hunter and Fire Elemental replays drain the connection during combat and wait for the expected publication. The driver retries actual holder refusals at the same semantic time. The replay uses the existing PostgreSQL owner's Bundle combat-room binding.
- W10 supplies the installed source fixture's room directly for its offer. W01c's retained attack cases use the same room lookup as the production monster AI. Both Bundle gate tests pass with their recorded accessor inventory.
- The W01c reconnect, W10 Primal, W13 daily boost and W15b settlement cases wait for transport closure, a durable entry or a commit-pause notification where they previously wrapped the wait in a fixed timer.
- W15b grants the same backpack in the settlement and refusal cases. The wrong-world and dead-actor cases each observed `Committed` with their guards disabled and `Rejected` after restoration.

Validation used PostgreSQL 18.6. All 36 dispatch cases and both Bundle gates passed. The nine PostgreSQL replay and recovery cases and three client replay cases each passed in three runs. The PostgreSQL test binary used a local targeted mount to fit the compiler memory budget. Formatting and strict all-target Clippy passed on the normal tree. Both shard layouts covered all 4,338 named tests with zero duplicates. Their largest shards were 5.056 MB and 4.959 MB against the 5.5 MB budget.
