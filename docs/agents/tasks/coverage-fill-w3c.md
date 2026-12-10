# Wave 3 coverage fill

## M10

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/paced_movement/special_movement.rs:948`. Crystal 201189f8 `data/items/items.xml:4473-4491,77102-77110` and `src/game/game.cpp:3079,3144,13035` specify the recurring trap transforms. After a PostgreSQL-backed STEP closed blade 2145 to 2146, it was expected to reopen to 2145 at 10,000,000 µs. Advancing the movement owner to that deadline left 2146 closed. The routed transform arms no decay. Full recurring parity requires changing the quest movement timer in `crates/gameplay/world/src/map/facts/quest_callbacks.rs:1281`, whose expiration is one-shot and also owns other mechanics' timed items. The failing regression is preserved in commit `28a4f7212ed8dd57b25f03daf88429b59c880279` as `m10_traps_timed_blades_and_spikes_cycle_at_crystal_deadlines`. The run stopped at the first deadline, before the next blade transition and the spike deadlines.
