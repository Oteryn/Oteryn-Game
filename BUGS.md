# I04 writing coverage

- NOT FIXED. `crates/gameplay/durability/src/durability/item_text.rs:270`. Crystal 201189f8 `src/game/game.cpp:4967` rejects a 1,024-byte UTF-8 book inscription with a 1,023-byte maximum. The PostgreSQL boundary probe expected `TooLong` and received `TextWritten` for 512 instances of “é”. The current inscription protocol exposes the limit in Unicode scalar values (`crates/protocol-oteryn/src/item_inscription.rs:42`), so enforcing the donor's byte limit would require changing the client and wire contract.
