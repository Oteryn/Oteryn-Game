# S19 defects

- `crates/gameplay/dispatch/src/gameplay_transport/player_typing.rs:126` — After the author disconnected and resumed, an eligible observer that had already received start should receive stop. The baseline returned `None` and left the observer showing start. Fixed in `f098cf83f724a0b637597a7de2c955c8d5ea7613`.
