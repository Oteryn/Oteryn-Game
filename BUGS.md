# S06 bugs

- **NOT FIXED** — `crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs:422`. A mounted player takes a normal step onto the existing map fixture's verified protection tile. Expected mount look and speed bonus `(0, 0)`. PostgreSQL-independent Channel test observed `(370, 10)`. The failed assertion is at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s06_protection_zone.rs:82` in draft commit `7608a580180960a74677bc8822f12431941df6a6`. Supporting automatic dismount and remount requires a change in the shared movement transition path.
