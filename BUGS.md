# Bugs

## E02 defects

- `apps/client/src/features/0003-npc-service/protocol.rs:37` (base). Expected the NPC tab to retain the greeting when the exchange amount prompt arrived. It displayed only the amount prompt. Fixed in `d7fe4b1ac5731c6d90a27ee9b695e557567c7943`.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:89` (base). Crystal quotes 1 platinum for 100 gold. The route quoted 100 platinum for 1 gold. The same reversed template affected crystal-to-platinum. Fixed in `94b6eb4b08248987aaee81bc1231a7cfe903a794`.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:319` (base). Resuming after a settled exchange should return one historical “Here you are.” The duplicate command replayed successfully and the purse was converted once, but no historical line arrived. Fixed in `76f61ca9837d2dd67daf88c7035aac7d9c0235bc`.
