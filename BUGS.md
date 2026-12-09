# S03 defects found by the new tests

- `crates/gameplay/dispatch/src/gameplay_transport/guild_bank.rs:188` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected a committed withdrawal with a lost acknowledgement to reconcile its ordinal and replay the durable reply. PostgreSQL committed command 68, ordinal 4, but the original reservation remained non-resumable. Fix `2d6ecbdf58a0acd98b6de436efeaa62300ea3882`.
