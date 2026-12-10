# Bugs

## E02 defects

- `apps/client/src/features/0003-npc-service/protocol.rs:37` (base). Expected the NPC tab to retain the greeting when the exchange amount prompt arrived. It displayed only the amount prompt. Fixed in `d7fe4b1ac5731c6d90a27ee9b695e557567c7943`.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:89` (base). Crystal quotes 1 platinum for 100 gold. The route quoted 100 platinum for 1 gold. The same reversed template affected crystal-to-platinum. Fixed in `94b6eb4b08248987aaee81bc1231a7cfe903a794`.
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:319` (base). Resuming after a settled exchange should return one historical “Here you are.” The duplicate command replayed successfully and the purse was converted once, but no historical line arrived. Fixed in `76f61ca9837d2dd67daf88c7035aac7d9c0235bc`.

## E08

- **NOT FIXED** — `crates/gameplay/dispatch/src/gameplay_transport/depot_search.rs:195`. With 3 depot, 4 stash and 2 Inbox units, the requested single Retrieve All returned `Retrieved(4)` in PostgreSQL, where the draft expected `Retrieved(9)`. The v1 contract gives the stash balance and the depot/Inbox batch separate durable owners and immutable receipts. Moving all three sources in one command with a recoverable aggregate result requires a shared durable transaction and receipt contract across the stash and item-loop mechanics. The passing PostgreSQL case verifies a four-unit stash withdrawal followed by a five-unit depot and Inbox batch, with exact custody after each command.

- **FIXED** — `crates/client-ui/src/features/0153-depot-search/protocol.rs:69`. After an accepted capacity refusal, the mixed result should retain depot 3 and Inbox 2 and show the capacity message. The captured-reply regression failed with an empty result list before the fix and passed afterward. Fix commit `481af72179db145e4bf7b0923d685ea948417fcd`.

## E09 mail regressions

- **OPEN** — `crates/gameplay/durability/src/durability/mail.rs` returns `UnknownRecipient` for an unaddressed parcel. MAIL-0 §7 requires `NoAddress` with unchanged custody. The candidate fix added a variant to the public `MailPostRefusal` enum. See PACKAGE-NOTES.md.

## I04 writing coverage

- NOT FIXED. `crates/gameplay/durability/src/durability/item_text.rs:270`. Crystal 201189f8 `src/game/game.cpp:4967` rejects a 1,024-byte UTF-8 book inscription with a 1,023-byte maximum. The PostgreSQL boundary probe expected `TooLong` and received `TextWritten` for 512 instances of “é”. The current inscription protocol exposes the limit in Unicode scalar values (`crates/protocol-oteryn/src/item_inscription.rs:42`), so enforcing the donor's byte limit would require changing the client and wire contract.

- FIXED in `6eed268a5323784daf7126746acbe86abeca9630`. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/mail.rs:9`. Command 124 with item handle zero should return `Rejected` and preserve the saved text revision. On the base, the connection ended with `early eof` before the client received a result. The route now sends the unresolved handle to the mail owner for its typed refusal.

## I15 production findings

- `crates/gameplay/dispatch/src/gameplay_transport/equipment_move.rs:965`. After a lost equip acknowledgement and successful replay, five damage should leave HP and MP at `(1000, 92)`. The hit left them at `(995, 102)` because receipt recovery skipped the equipment refresh. Fixed in `ebc88bd4d7789a954f48e0d8bb2d093f3911862d`.

## I17b

- `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:326` returned `Rejected` for a revoked managed bag with fallback enabled and space in the main backpack. Expected `Moved` with the worn item placed exactly once in the main backpack. Fixed in `6329cd25857a3ef1c364c96dc313d0dff8b4aadd`.
