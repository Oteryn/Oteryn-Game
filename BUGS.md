# M11a Levitate

- NOT FIXED — [runtime_actor_spell.rs:1260](crates/gameplay/entities/src/carrier/runtime_actor_spell.rs#L1260). Crystal `201189f8`, `data/scripts/spells/support/levitate.lua:12–13`, permits landing on an occupied tile via `FLAG_IGNOREBLOCKCREATURE`. The PostgreSQL wire regression expected `Cast` and received `Rejected`. The shared relocation carrier checks physical occupants and outstanding destination reservations together. Preserving the reservation checks while honoring the Levitate rule requires a change to the shared movement occupancy contract used by other mechanics.
