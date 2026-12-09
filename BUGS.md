# M04 bugs

- `crates/gameplay/entities/src/carrier/forced_player_step.rs:22` — A pusher that lost and regained control during a pending step was expected to receive `NotPossible` without moving the target. The old push returned `Moved` and relocated the target after the new controller resumed. Fixed in `e9aaa7e5f8f68277a1393b65903a00b574b97b36`.
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:660` — The existing player-push case expects wire result `Moved` (1) but receives `NotPossible` (4) after the movement operation deadline. Reproduced with both the base production source and the M04 fix. The existing fixture and its deadline are outside the changes in this branch.
