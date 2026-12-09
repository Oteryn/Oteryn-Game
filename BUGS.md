# M04 bugs

- `crates/gameplay/entities/src/carrier/forced_player_step.rs:22` — A pusher that lost and regained control during a pending step was expected to receive `NotPossible` without moving the target. The old push returned `Moved` and relocated the target after the new controller resumed. Fixed in `e9aaa7e5f8f68277a1393b65903a00b574b97b36`.
