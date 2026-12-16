// Shared E05 qualification inputs. The Market wire ABI and settlement owner define the
// row states and identity (protocol-oteryn/src/market.rs, durability/market/settlement.rs).
// Crystal 201189f8 send_first_items.lua (oteryn-gameplay-items starting_loadout).
pub const ROPE: u32 = 3003;
pub const AMOUNT: u32 = 1;
pub const PRICE: u64 = 100;

/// Derive the placement's offer ID from its admitted session and outgoing command ID.
pub fn offer_id(session: &[u8; 16], command: u64) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"oteryn:market-transaction:v1");
    hash.update(session);
    hash.update(command.to_be_bytes());
    let mut id = [0; 16];
    id.copy_from_slice(&hash.finalize()[..16]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}
