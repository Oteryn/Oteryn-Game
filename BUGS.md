# I04 writing coverage

- NOT FIXED. `crates/gameplay/durability/src/durability/item_text.rs:270`. Crystal 201189f8 `src/game/game.cpp:4967` rejects a 1,024-byte UTF-8 book inscription with a 1,023-byte maximum. The PostgreSQL boundary probe expected `TooLong` and received `TextWritten` for 512 instances of “é”. The current inscription protocol exposes the limit in Unicode scalar values (`crates/protocol-oteryn/src/item_inscription.rs:42`), so enforcing the donor's byte limit would require changing the client and wire contract.

- FIXED in `6eed268a5323784daf7126746acbe86abeca9630`. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/mail.rs:9`. Command 124 with item handle zero should return `Rejected` and preserve the saved text revision. On the base, the connection ended with `early eof` before the client received a result. The route now sends the unresolved handle to the mail owner for its typed refusal.
