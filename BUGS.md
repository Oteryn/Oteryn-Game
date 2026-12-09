# ADD-0012

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/item_move.rs:657` rejects a command-9 drag from an equipment slot to reachable ground with `NotSupported`. The requested outcome is `Moved`, with the slot cleared and one durable placement at the chosen tile. An atomic transfer requires a migration. `apps/game-server/migrations/0128_item_loop_move.sql:63` and `:85` have no equipped source for a ground placement. The route's existing test documents the refusal at `crates/gameplay/dispatch/src/gameplay_transport/item_move_tests.rs:1193`.
