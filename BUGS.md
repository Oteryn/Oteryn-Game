# S05 defects

- Fixed in `775d0c24096d07056fd9a62b6762213e30d17e3b`. `crates/gameplay/dispatch/src/gameplay_transport/house_intent.rs:157` returned the generic house rejection (disposition 2) for a 90-gold bid plus 20 gold in rent against a 100-gold balance. The expected reply was InsufficientFunds (disposition 8), using the existing house disposition.
- NOT FIXED. `crates/gameplay/dispatch/src/gameplay_transport/house_intent.rs:160` returns the generic house rejection for an expired personal auction. HOUSE-OWN-0 §11 specifies AuctionClosed. The durable owner exposes Closed, but a distinct client reply requires extending the wire contract.
