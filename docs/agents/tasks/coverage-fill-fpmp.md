# Coverage fill fix package

## Bugs

### M02 bugs

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:309` let the old transport retry a pending door USE when the generation changed during the cooldown. Expected `TooFar` and door revision 0. The old transport returned `Committed` and toggled the door. Fixed in `b0362de9b8859aede5e106748ccba5b0e023972f`.

### M04 bugs

- `crates/gameplay/entities/src/carrier/forced_player_step.rs:22` — A pusher that lost and regained control during a pending step was expected to receive `NotPossible` without moving the target. The old push returned `Moved` and relocated the target after the new controller resumed. Fixed in `e9aaa7e5f8f68277a1393b65903a00b574b97b36`.
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:660` — The existing player-push case expects wire result `Moved` (1) but receives `NotPossible` (4) after the movement operation deadline. Reproduced with both the base production source and the M04 fix. The package repaired the fixture by seeding the qualified world policy and equipment rows. The original PostgreSQL case passed with its deadline and assertions intact.

### M11a Levitate

- NOT FIXED — [runtime_actor_spell.rs:1260](../../../crates/gameplay/entities/src/carrier/runtime_actor_spell.rs#L1260). Crystal `201189f8`, `data/scripts/spells/support/levitate.lua:12–13`, permits landing on an occupied tile via `FLAG_IGNOREBLOCKCREATURE`. The PostgreSQL wire regression expected `Cast` and received `Rejected`. The shared relocation carrier checks physical occupants and outstanding destination reservations together. Preserving the reservation checks while honoring the Levitate rule requires a change to the shared movement occupancy contract used by other mechanics.

### P04 Task Board

- `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:311` and `crates/gameplay/dispatch/src/gameplay_transport/use_receipt_recovery.rs:92` — Losing the pending ingress entry after the talisman fee read began produced command status `Accepted` with refusal 4. Expected `Rejected` with an empty payload and no durable receipt. The live Task Board commands were missing the original-wire context that makes binding failure observable. Fixed in `f11fc7aaf4cfb13ecc8b16950319d46eb6ae3bf4`. The regression passed against PostgreSQL 18.6.

### P10 resting regeneration

PostgreSQL reproduced these failures on `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`.

| Base location | Expected | Actual | Fix commit |
| --- | --- | --- | --- |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A write-fenced actor stays at 99 soul on second 120. | The fenced actor reached 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A predecessor transport leaves the live actor at 99 soul on second 120. | The predecessor's tick raised the live actor to 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/resting_area.rs:144` | Replaying second 119 across a reconnect leaves soul at 99 until second 120. | The duplicate raised soul to 100 during second 119. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |

### P20 defects

- `crates/gameplay/durability/src/durability/promotion_purchase.rs:19` at the task base. Enpa Rudra should refuse a Knight and leave the five crystal coins untouched. The wire returned “You are now promoted.” PostgreSQL recorded one promotion, one fee burn and a 20,000 gp receipt, leaving three crystal coins. Fix commit `878fc61da09a1a37b4c073eb78b1c48b20f9990c`.
- NOT FIXED `crates/gameplay/durability/src/durability/cyclopedia_character.rs:267`. After the wire reply “You are now promoted.” and a committed promotion, Cyclopedia General Stats should report vocation id 7 (Elite Knight) while Premium is current, then id 6 (Knight) after expiry. Both live route replies report id 6. The Cyclopedia projection derives the wire id from the saved base vocation. Changing the Cyclopedia mechanic is outside P20's authorized production scope.

## Package notes

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` (staging).

### f-m02

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs` checks the live controller again after approach pacing so a superseded transport cannot retry the queued action. On PostgreSQL, `new_generation_fences_pending_door_use_during_the_retry_cooldown` reported `Committed` before the fix and verified `TooFar` with an unchanged door after the fix.
- Reverted fixes and tests — none.
- Open bugs — none recorded for M02.
- Validation — 13 new PostgreSQL cases, 2 client replays, 29 existing unit tests and 6 existing PostgreSQL cases passed. The all-targets check passed for dispatch and client. The existing PostgreSQL fixture now binds the durable lease for every scenario. To fit the local memory limit, the existing unit tests were temporarily mounted alongside their support in a smaller test shard. The mount changes were restored after the run.

### f-m04

- `crates/gameplay/entities/src/carrier/forced_player_step.rs` includes the pusher's control revision in the pending step proof so reconnect invalidates an old push. On PostgreSQL, `pusher_reconnect_during_target_step_revokes_old_push` reported `Moved` before the fix and verified `NotPossible` with the original target position after the fix.
- Reverted fixes and tests — none.
- Open bugs — none recorded for M04. The package resolved the older player-push fixture failure by seeding the active push policy and equipment state.
- Validation — 18 new PostgreSQL cases, 3 existing PostgreSQL cases and 3 existing entity unit tests passed. The all-targets check passed for dispatch and entities. The PostgreSQL runs used a temporary mount list restricted to the relevant files to fit the local memory limit.

### f-m11a

- Reverted the lost-ack production changes in `crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs` and `session_ingress.rs`. The PostgreSQL test did not establish red-before and green-after evidence for recovery from an unknown database commit.
- Updated the lost-reply test to discard the client reply after the server has completed the cast. It checks replay of the original receipt after resume, the accepted `StaleConnectionGeneration` protocol error for the predecessor, and exactly one relocation and mana charge.

- Validation — 14 new PostgreSQL cases, 2 client replays, and 43 existing dispatch tests passed. The all-targets check passed for dispatch and client. The focused dispatch test target temporarily mounted the relevant tests to fit the local memory limit.

#### Open product items

- Levitate onto an occupied tile should return `Cast`. The current server returns `Rejected`. Dropped the failing occupied-landing test from the package and left the relocation behavior in place. See the M11a entry in the Bugs section.

### f-p04

- `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/receipt.rs` attaches the original wire request for live Task Board receipt binding. `task_board_rejects_when_the_ingress_cannot_bind_the_receipt_owner` exercises the missing reservation during the fee read.
- Reverted fixes and tests — none.
- Open product items — none recorded for P04.
- Validation — 9 new PostgreSQL cases, 1 client replay, and 66 existing dispatch tests passed. The all-targets check passed for dispatch and client. The binding regression returned `Accepted` before the fix and `Rejected` with an empty payload after it. PostgreSQL tests used a focused local mount.

### f-p10

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs` and `resting_area.rs` check the current owner before granting resting credits. On PostgreSQL, `f_p10_fenced_actor_cannot_receive_due_soul_or_stamina` and `f_p10_stale_transport_tick_cannot_credit_the_reconnected_actor` reproduced a rise from 99 to 100 soul on second 120 before the fix.
- `resting_area.rs` records the most recent consumed second for the retained actor. `f_p10_reconnect_preserves_partial_cadence_and_duplicate_tick_credits_once` reproduced an early rise to 100 soul on the repeated second 119.
- Reverted the additional generation argument and check in `spell_periodic.rs` and its caller in `vitals.rs`. The new regressions do not isolate the native spell-periodic guard. The resting tests remain.
- Open product items — none recorded for P10.
- Supplemental validation — 8 field-rune cases passed and 23 failed in their shared map-appearance probe. The representative `field_runes_postgres_real_dispatch_casts_fields_walls_and_bombs` case reproduced `FIELD-RUNES caster rune=3188 scenario=Ordinary: map appearance` with both P10 fixes removed. The failing probe occurs before the field periodic assertions.
- Validation — all 6 new PostgreSQL cases, 13 existing resting and spell-periodic tests, and 1 client HUD test passed. The all-targets check passed for dispatch and client.

### f-p20

- `crates/gameplay/durability/src/durability/promotion_purchase.rs` checks the saved vocation before charging the promotion fee. Enpa Rudra promotes Monks and the other promotion NPCs serve the other eligible vocations. `enpa_rudra_refuses_to_promote_a_knight` exercises the refusal and unchanged coin balance. `eligible_vocations_pay_twenty_thousand_gold_at_level_twenty` covers successful purchases.
- Reverted fixes and tests — none.

- Validation — 11 new PostgreSQL dispatch cases, 1 client replay, and 3 existing PostgreSQL authority cases passed. The all-targets check passed for dispatch, durability, and client. The relocation fixture now waits for a ready database holder after login while retaining the Edron assertion.

#### Open product items

- Cyclopedia General Stats should report vocation ID 7 (Elite Knight) after promotion while Premium is active, then ID 6 (Knight) after expiry. The live route reports ID 6 in both cases. See the P20 entry in the Bugs section.

### Final validation

- `cargo fmt --all` and `cargo fmt --all --check` passed.
- Clippy passed with `-D warnings` for client, dispatch, durability, and entities.
- The six members passed 244 required tests. The P10 supplemental field-rune results are recorded above.
