# M02 bugs

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:309` let the old transport retry a pending door USE when the generation changed during the cooldown. Expected `TooFar` and door revision 0. The old transport returned `Committed` and toggled the door. Fixed in `b0362de9b8859aede5e106748ccba5b0e023972f`.

# M04 bugs

- `crates/gameplay/entities/src/carrier/forced_player_step.rs:22` — A pusher that lost and regained control during a pending step was expected to receive `NotPossible` without moving the target. The old push returned `Moved` and relocated the target after the new controller resumed. Fixed in `e9aaa7e5f8f68277a1393b65903a00b574b97b36`.
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:660` — The existing player-push case expects wire result `Moved` (1) but receives `NotPossible` (4) after the movement operation deadline. Reproduced with both the base production source and the M04 fix. The package repaired the fixture by seeding the qualified world policy and equipment rows. The original PostgreSQL case passed with its deadline and assertions intact.

# M11a Levitate

- NOT FIXED — [runtime_actor_spell.rs:1260](crates/gameplay/entities/src/carrier/runtime_actor_spell.rs#L1260). Crystal `201189f8`, `data/scripts/spells/support/levitate.lua:12–13`, permits landing on an occupied tile via `FLAG_IGNOREBLOCKCREATURE`. The PostgreSQL wire regression expected `Cast` and received `Rejected`. The shared relocation carrier checks physical occupants and outstanding destination reservations together. Preserving the reservation checks while honoring the Levitate rule requires a change to the shared movement occupancy contract used by other mechanics.

# P04 Task Board

- `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:311` and `crates/gameplay/dispatch/src/gameplay_transport/use_receipt_recovery.rs:92` — Losing the pending ingress entry after the talisman fee read began produced command status `Accepted` with refusal 4. Expected `Rejected` with an empty payload and no durable receipt. The live Task Board commands were missing the original-wire context that makes binding failure observable. Fixed in `f11fc7aaf4cfb13ecc8b16950319d46eb6ae3bf4`. The regression passed against PostgreSQL 18.6.

# P10 resting regeneration

PostgreSQL reproduced these failures on `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`.

| Base location | Expected | Actual | Fix commit |
| --- | --- | --- | --- |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A write-fenced actor stays at 99 soul on second 120. | The fenced actor reached 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A predecessor transport leaves the live actor at 99 soul on second 120. | The predecessor's tick raised the live actor to 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/resting_area.rs:144` | Replaying second 119 across a reconnect leaves soul at 99 until second 120. | The duplicate raised soul to 100 during second 119. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |

# P20 defects

- `crates/gameplay/durability/src/durability/promotion_purchase.rs:19` at the task base. Enpa Rudra should refuse a Knight and leave the five crystal coins untouched. The wire returned “You are now promoted.” PostgreSQL recorded one promotion, one fee burn and a 20,000 gp receipt, leaving three crystal coins. Fix commit `878fc61da09a1a37b4c073eb78b1c48b20f9990c`.
- NOT FIXED `crates/gameplay/durability/src/durability/cyclopedia_character.rs:267`. After the wire reply “You are now promoted.” and a committed promotion, Cyclopedia General Stats should report vocation id 7 (Elite Knight) while Premium is current, then id 6 (Knight) after expiry. Both live route replies report id 6. The Cyclopedia projection derives the wire id from the saved base vocation. Changing the Cyclopedia mechanic is outside P20's authorized production scope.
