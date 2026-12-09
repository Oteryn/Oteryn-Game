# Bugs found during coverage work

- FIXED W13 `crates/gameplay/dispatch/src/gameplay_transport/daily_boost.rs:123`. A served query with empty candidate pools should return an empty rejection. It returned Accepted with the cached epoch 0 selection. Fix commit `9805ac8ea846ff2e7134a411cc96aa354cea2fb7`.
