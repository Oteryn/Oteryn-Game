//! Client half of the existing asymmetric HOUSE-TRANSFER-1 codec.
use oteryn_protocol_oteryn::charm::CyclopediaWireError as Error;
pub use oteryn_protocol_oteryn::house_transfer::*;

pub fn encode_house_transfer_intent(intent: &HouseTransferIntent) -> Result<Vec<u8>, Error> {
    if intent.house.len() > 512 {
        return Err(Error::LimitExceeded);
    }
    let mut out = vec![8, if intent.exit { 2 } else { 1 }, 18];
    varint(&mut out, intent.house.len() as u64);
    out.extend_from_slice(intent.house.as_bytes());
    // Keep the protocol owner authoritative for input validation.
    decode_house_transfer_intent(&out)?;
    Ok(out)
}
fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}
