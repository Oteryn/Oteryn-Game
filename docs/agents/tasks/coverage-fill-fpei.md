# Coverage fill fix package

The package starts at staging commit `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d`.

## f-e02 · Coin exchange

- `apps/client/src/features/0003-npc-service/protocol.rs` retains the greeting when the same NPC sends the amount prompt. `recorded_exchange_updates_history_and_inventory_and_reconnect_closes_prompt` failed with only the prompt on the base and passed with the fix.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs` quotes the paid denomination before the received denomination for both downgrades. `coin_exchange_matches_crystal_prompt_order_and_denomination_boundaries` reproduced the reversed platinum-to-gold quote on PostgreSQL and passed the check for both downgrades with the fix.
- The same dispatch file retains the settled reply across a lost acknowledgement. `coin_exchange_replays_one_historical_reply_after_the_socket_loses_confirmation` produced an empty reply on PostgreSQL with the fix removed and received exactly one historical reply with the fix.
- All three fixes retained. All-targets checks passed for the client and dispatch crates. Seven new tests passed (one client and six PostgreSQL), six existing NPC service unit cases passed, and three existing coin PostgreSQL cases passed.

Two existing PostgreSQL failures reproduced at clean `origin/staging` (`f0f2db01c9277b6d82d637c70cd818c876461706`).

- `coin_use_postgres_wire_atomic_replay_and_refusals` received a completion under the stale fence.
- `n5_magic_converter_plain_and_targeted_toggles_use_live_wire_handles` received a USE result after loss of the acknowledgement.

The complete dispatch test harness and the four-way dedicated shard exceeded the local memory limit. Targeted PostgreSQL tests use the repository's shard mechanism with sixteen shards and a Cargo command-line override for dispatch debug information.

The existing coin parser unit test and all 14 `bundle_gates_tests` passed in a temporary focused harness after the primary dispatch shard also hit the compiler memory limit. The harness included the original bundle guard file and used the original coin test and helper bodies.

## f-e08 · Depot search

- Retained the fix in `crates/client-ui/src/features/0153-depot-search/protocol.rs` that preserves search results on a capacity refusal. `depot_search_capacity_refusal_keeps_mixed_counts_and_retrieve_available` returned an empty list with the fix removed and retained the expected depot and Inbox counts with it restored.
- All-targets checks passed for client UI and dispatch using the selected dispatch PostgreSQL shard. Eleven new cases passed (one client UI and ten PostgreSQL), along with the existing depot-search UI test. No fixes were reverted.
- Open in `BUGS.md`: Retrieve All takes two commands when stock spans the stash, depot and Inbox. A single recoverable command would require a shared durable transaction and receipt contract.

## f-e09 · Mail

- Reverted the changes in `crates/gameplay/durability/src/durability/mail.rs` and `crates/gameplay/dispatch/src/gameplay_transport/mail.rs`. Adding `NoAddress` to the public `MailPostRefusal` enum breaks exhaustive downstream matches.
- Removed the member's dedicated `unaddressed_parcel_keeps_sender_custody` regression, which requires that new enum variant. The unaddressed-parcel outcome remains open in `BUGS.md`.
- All-targets checks passed for the client, game-server, dispatch, and durability crates with a dispatch shard selected. Seven new cases passed (two client and five PostgreSQL), as did nine existing mail-posting PostgreSQL cases, three recipient PostgreSQL cases, and both dispatch mail units in a temporary focused harness.

The existing dispatch mail replay PostgreSQL test also passed.

## f-i04 · Writing

- Retained the fix in `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/mail.rs` that sends zero writing handles to the existing typed refusal. `f_i04_zero_handle_is_rejected_and_leaves_text_revision_unchanged` failed with `early eof` before the fix and passed with a rejection and unchanged revision afterward.
- All-targets checks passed for client and dispatch with the selected dispatch shard. Ten new cases passed (one client and nine PostgreSQL), plus five existing command-124 PostgreSQL route cases. No fixes were reverted.
- Open in `BUGS.md`: Crystal uses a UTF-8 byte limit for inscriptions. The current public protocol expresses the limit in Unicode scalar values.

## f-i15 · Energy Ring

- Retained the fix in `crates/gameplay/dispatch/src/gameplay_transport/equipment_move.rs` that marks equipment for refresh when an equipment move's commit acknowledgement is lost. On PostgreSQL, `energy_ring_equip_ack_loss_replays_once_and_expiry_rejects_the_old_fence` yielded HP and MP `(995, 102)` before the fix and `(1000, 92)` afterward.
- All-targets checks passed for client and dispatch with the selected dispatch shard. Five new cases passed (one client and four PostgreSQL), as did the two existing equipment-move unit tests. The unit tests ran in the PostgreSQL shard using a temporary local change to their mount condition. The merge contains the original condition. No fixes were reverted.
- Existing `energy_ring_postgres_dispatch_equip_damage_pause_and_expiry` returned `Rejected` where it expected `Moved`. The same assertion failed on clean `origin/staging` (`f0f2db01c9277b6d82d637c70cd818c876461706`).

## f-i17b · Hotkey unequip

- Retained the fix in `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs` that uses the configured main-backpack fallback when the managed bag has left carried custody. `revoked_managed_bag_uses_configured_main_backpack_fallback` returned `Rejected` without the fix and proved one move into the main backpack afterward.
- Nine existing PostgreSQL hotkey cases initially failed on the package. All ten existing hotkey cases passed on clean `origin/staging` at `f0f2db01c9277b6d82d637c70cd818c876461706`. Adapted the combat lease setup from `19490df95` to the pinned base in `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs`, using the same binding API as the new I17b cases. All ten existing PostgreSQL hotkey cases then passed on the package.
- All-targets checks passed for client, dispatch, and durability with the selected dispatch shard. Seven new cases passed (one client and six PostgreSQL), and six existing durability hotkey unit tests passed. No fixes were reverted.
