# M02 bugs

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:309` let the old transport retry a pending door USE when the generation changed during the cooldown. Expected `TooFar` and door revision 0. The old transport returned `Committed` and toggled the door. Fixed in `b0362de9b8859aede5e106748ccba5b0e023972f`.

# M04 bugs

- `crates/gameplay/entities/src/carrier/forced_player_step.rs:22` — A pusher that lost and regained control during a pending step was expected to receive `NotPossible` without moving the target. The old push returned `Moved` and relocated the target after the new controller resumed. Fixed in `e9aaa7e5f8f68277a1393b65903a00b574b97b36`.
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:660` — The existing player-push case expects wire result `Moved` (1) but receives `NotPossible` (4) after the movement operation deadline. Reproduced with both the base production source and the M04 fix. The package repaired the fixture by seeding the qualified world policy and equipment rows. The original PostgreSQL case passed with its deadline and assertions intact.

# M11a Levitate

- NOT FIXED — [runtime_actor_spell.rs:1260](crates/gameplay/entities/src/carrier/runtime_actor_spell.rs#L1260). Crystal `201189f8`, `data/scripts/spells/support/levitate.lua:12–13`, permits landing on an occupied tile via `FLAG_IGNOREBLOCKCREATURE`. The PostgreSQL wire regression expected `Cast` and received `Rejected`. The shared relocation carrier checks physical occupants and outstanding destination reservations together. Preserving the reservation checks while honoring the Levitate rule requires a change to the shared movement occupancy contract used by other mechanics.

# P04 Task Board

- `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:311` and `crates/gameplay/dispatch/src/gameplay_transport/use_receipt_recovery.rs:92` — Losing the pending ingress entry after the talisman fee read began produced command status `Accepted` with refusal 4. Expected `Rejected` with an empty payload and no durable receipt. The live Task Board commands were missing the original-wire context that makes binding failure observable. Fixed in `f11fc7aaf4cfb13ecc8b16950319d46eb6ae3bf4`. The regression passed against PostgreSQL 18.6.
