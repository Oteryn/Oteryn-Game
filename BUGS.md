# E06 production findings

- **NOT FIXED** — Expected Market history to identify an expired offer and show its residual amount and returned sell stock. The dispatch route projects all terminal reasons as state 2 (`crates/gameplay/dispatch/src/gameplay_transport/market.rs:408`), and `MarketRow` carries a single amount with no returned-stock field (`crates/protocol-oteryn/src/market.rs:120`). The client shows that amount and a numeric state (`apps/client/src/bevy_shell/game_ui/market/offers/widgets.rs:50`). A fix requires changing the Market history wire contract.
