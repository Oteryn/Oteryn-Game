# Fix package

## f-e02 · Coin exchange

- `apps/client/src/features/0003-npc-service/protocol.rs` retains the NPC transcript across prompts for the same conversation. `recorded_exchange_updates_history_and_inventory_and_reconnect_closes_prompt` lost the greeting with staging code.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs` quotes downgrade amounts in the order they are paid and received. `coin_exchange_matches_crystal_prompt_order_and_denomination_boundaries` received 100 platinum for 1 gold with staging code.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs` retains the settled reply for the existing NPC reconnect path. `coin_exchange_replays_one_historical_reply_after_the_socket_loses_confirmation` received zero historical replies with staging code.

All three regressions passed with the fixes restored. The new tests passed on the package tree (one client replay and six PostgreSQL cases). The existing client NPC suite passed all six cases. No E02 production changes were reverted.

The unsharded all-targets check passed for `oteryn-client` and `oteryn-gameplay-dispatch`. The existing dispatch amount-parser test passed in a focused secondary shard with its test body and production code intact. The existing PostgreSQL coin-exchange module had three passes and the two failures below.

## Pre-existing staging reds

Each test below failed twice against local PostgreSQL in a clean detached checkout of the package's staging base, `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d`. Each reproduced the candidate assertion.

- `coin_use_postgres_wire_atomic_replay_and_refusals` at `postgres_tests/coin_exchange.rs:739`.

  ```text
  assertion failed: owner.use_item_completion(deps.actor,
              UseCommand { item_fence: Some(stale), ..command },
              ItemKey::Instance(id(222))).await.is_none()
  ```

- `n5_magic_converter_plain_and_targeted_toggles_use_live_wire_handles` at `postgres_tests/support/rust_lottery_fixtures.rs:127`.

  ```text
  lost acknowledgement returned a USE result
  ```

- `inbox_container_dispatch_opens_delivered_mail_and_withdraws_exact_root`, at `postgres_tests/depot_dispatch/mail_cases.rs:911`, failed twice on the same clean staging SHA and on the E09 candidate.

  ```text
  assertion `left == right` failed
    left: "Fixture Hero\nThais"
   right: "Fixture Hero"
  ```

- `energy_ring_postgres_dispatch_equip_damage_pause_and_expiry`, at `postgres_tests/energy_ring.rs:48`, failed twice on the same clean staging SHA and in an isolated I15 candidate run.

  ```text
  assertion `left == right` failed
    left: Rejected
   right: Moved
  ```

- Nine existing hotkey equipment tests failed twice on the same clean staging SHA. The same assertions failed in the I17b run with the fallback fix removed and with it restored.

  `postgres_tests/support/hotkey_equip_fixtures.rs:358`
  ```text
  assertion `left == right` failed
    left: Rejected
   right: Moved
  ```

  - `hotkey_equip_postgres_nested_exchange_has_one_receipt_and_exact_edges`

  `postgres_tests/support/hotkey_equip_fixtures.rs:358`
  ```text
  assertion `left == right` failed
    left: Rejected
   right: NoRoom
  ```

  - `hotkey_equip_postgres_nested_exchange_full_main_refuses_atomically`

  `postgres_tests/support/hotkey_equip_fixtures.rs:421`
  ```text
  assertion `left == right` failed
    left: Rejected
   right: Moved
  ```

  - `hotkey_equip_postgres_dispatch_toggle_replay_and_durable_reload`
  - `hotkey_equip_postgres_first_started_copy_beats_unused_and_later_started`
  - `hotkey_equip_postgres_managed_destination_replay`
  - `hotkey_equip_postgres_nested_search_with_equipped_extra_quiver`
  - `hotkey_equip_postgres_nested_source_is_atomic_and_durable`
  - `hotkey_equip_postgres_pouch_source_replay_and_foreign_refusal`
  - `hotkey_equip_postgres_worn_item_toggles_with_spare_carried`

## f-e08 · Depot search

- `crates/client-ui/src/features/0153-depot-search/protocol.rs` retains the mixed search results and shows the capacity message after a refused retrieval. `depot_search_capacity_refusal_keeps_mixed_counts_and_retrieve_available` failed with an empty result list before the fix and passed with it restored.
- The all-targets check passed. Eleven new tests passed, including ten PostgreSQL cases. Six existing UI protocol tests passed, including depot search. The production fix was retained.
- Open in BUGS.md. A location-spanning Retrieve All still uses separate stash and depot/Inbox transactions and receipts.

## f-e09 · Mail posting

- Reverted the missing-address change in `crates/gameplay/durability/src/durability/mail.rs` and its mapping in `crates/gameplay/dispatch/src/gameplay_transport/mail.rs`. Adding `NoAddress` to the exhaustive public `MailPostRefusal` enum changes the Rust contract, even though the wire value already exists.
- Removed the dependent `unaddressed_parcel_keeps_sender_custody` case. The seven remaining new tests passed, including five PostgreSQL cases. Nine existing tests passed, including five PostgreSQL cases. One existing inbox test failed on both the package and staging. The all-targets check passed.
- Open in BUGS.md. Missing parcel addresses still return `UnknownRecipient` where MAIL-0 calls for `NoAddress`.

## f-i04 · Writable item text

- `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/mail.rs` sends a zero write handle to the mail owner for its existing typed rejection. `f_i04_zero_handle_is_rejected_and_leaves_text_revision_unchanged` failed at an early EOF before the fix and passed with it restored.
- The all-targets check passed. Ten new tests passed, including nine PostgreSQL cases. Four existing PostgreSQL write dispatch tests passed. The production fix was retained.
- Open in BUGS.md. The donor counts UTF-8 bytes and the current inscription contract counts Unicode scalar values.

## f-i15 · Energy Ring

- `crates/gameplay/dispatch/src/gameplay_transport/equipment_move.rs` sets the equipment refresh flag when an equip commit result is lost, so replay refreshes active shield effects. `energy_ring_equip_ack_loss_replays_once_and_expiry_rejects_the_old_fence` observed HP/MP `(995, 102)` before the fix and verified `(1000, 92)` after it.
- The all-targets check passed. Five new tests passed, including four PostgreSQL cases. Two focused equipment-move unit tests passed. The existing PostgreSQL Energy Ring case failed on both the package and staging. The production fix was retained.

## f-i17b · Hotkey equipment custody

- `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs` uses the configured main-backpack fallback when a managed destination leaves carried custody. `revoked_managed_bag_uses_configured_main_backpack_fallback` observed `Rejected` before the fix and verified `Moved` with a single backpack entry after it.

- The all-targets check passed. Seven new tests passed, including six PostgreSQL cases. Seven existing tests passed, including one hotkey equipment PostgreSQL case. Nine existing cases reproduced their failures twice on clean staging. The production fix was retained.

## Final checks

- `cargo fmt --all` and `cargo fmt --all --check` passed.
- Clippy with `-D warnings` passed for the client, client UI, game server, gameplay dispatch, and gameplay durability crates.
- Focused PostgreSQL dispatch tests and later all-targets checks used the repository's test shards. Three inline unit-test modules were mounted temporarily in a narrow shard to fit the local memory limit. The unit-test bodies and production code were exercised as written. The temporary mounts were restored before commit.
