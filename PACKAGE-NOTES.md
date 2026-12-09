# Fix package

Base staging commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d`.

## f-w01c

- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell.rs` publishes the Hunter arrow through the existing missile presentation path once the cast settles. `w01c_client_replays_hunter_arrow_and_health_in_original_wire_order_once` failed on PostgreSQL 18.6 with one health delta and no presentation batch when the fix was removed.
- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/source_items.rs` refreshes the current ground projection after a successful or reconciled source-item receipt. `w01c_client_replays_one_fire_elemental_field_and_exact_health` failed on PostgreSQL 18.6 with no field map delta when the fix was removed.

Both regression tests passed with their fixes restored. The Hunter case encountered a transient `HolderBusy(HolderBusy(()))` in the sequential batch and passed on an isolated PostgreSQL rerun. No W01c production changes or tests were reverted.

Validation passed for 11 new PostgreSQL cases, 10 existing PostgreSQL monster attack cases and three existing physical-spell unit tests. The full all-target Cargo check passed. The three unit tests ran with a local test-only shard guard adjustment to fit the compiler memory budget. The package retains the original guard.

## f-w10

- `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs` accepts Hazard selection in the admitted Primal Instance by applying the Channel-ID comparison only to Channel bindings. The world, runtime scope, ownership and session fences still apply. Both `f_w10_primal_client_lever_selection_and_return_match_postgres` and `f_w10_primal_lost_lever_ack_recovers_the_same_run_and_fences_stale_selection` returned `(Rejected, [], None)` before the fix and `(Accepted, [2, 2], None)` after it.

No W10 production changes or tests were reverted. The all-target Cargo check passed. Five new cases and three existing Hazard cases passed, using PostgreSQL for database cases.

## f-w13

- `crates/gameplay/dispatch/src/gameplay_transport/daily_boost.rs` rejects a query when the current content supplies no candidate pools, so a cached boost cannot be returned as current. `f_w13_query_without_candidate_pools_refuses_cached_boost` received the cached epoch-zero boost with `Accepted` before the fix and an empty `Rejected` reply with the fix.

No W13 production changes or tests were reverted. The existing client/server daily boost fixture rejected its first command on the prior production code too. Its setup now binds the current actor lease before dispatch, and the existing assertions pass unchanged. Both crates passed their all-target Cargo check. Seven new dispatch cases, three existing daily boost cases and one new client replay passed.

## f-w15b

- Reverted the entry-chest trade refusal in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs` and removed its dedicated `active_player_trade_blocks_chest_claim` test and fixture setup. The test observed `Committed` with an offered trade under the staging behavior. PLAYER-TRADE-0 §4 specifies that issuing a backpack mutation, including a reward mint, cancels a trade before transfer. The refusal would change that public contract. [Accepted trade decision](docs/architecture/reviews/OTERYN_GAME_PLAYER_TRADE0_DIRECT_PLAYER_TRADE_DECISION_2026-09-30.md#4-trade-session-trade-1-runtime)

Both catalogue fixtures initially failed with `StartNotEnterable`. The fixture uses Alawar’s east approach and selects an enterable neighbor for Ornamented Shield after booting the retained map. Its exact reward assertions are unchanged. The client replay fixtures now negotiate the required ITEM_USE_V1 capability, load the admitted map, and wait for the inventory projection before clicking. Both crates passed the all-target Cargo check. Twelve retained dispatch cases, four existing chest cases and two new client replay cases passed.

## Open BUGS.md items

- W15b remains an open product decision about whether entry chest claims should have a special trade refusal rule. [BUGS.md](BUGS.md#w15b)

## Final validation

- `cargo fmt --all` and `cargo fmt --all --check` completed.
- Strict all-target Clippy passed for `oteryn-gameplay-dispatch` and `oteryn-client`.
