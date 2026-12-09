# S19 defects

- `crates/gameplay/dispatch/src/gameplay_transport/player_typing.rs:126` — After the author disconnected and resumed, an eligible observer that had already received start should receive stop. The baseline returned `None` and left the observer showing start. Fixed in `f098cf83f724a0b637597a7de2c955c8d5ea7613`.
- `crates/client-ui/src/features/0233-player-typing/state.rs:24` — A resumed session should clear the previous indicator for a speaker still in its spatial snapshot. The baseline preserved the indicator through session initialization. Fixed in `c6e89c00503e1da50412c0744ae89bf771b063b5`.
