//! Generic rotation names an observed map placement or live item handle.
use crate::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use crate::world_map::MAP_TARGET_BYTES;
use crate::world_object::{
    UseTarget, WorldObjectError, decode_use_intent_target, encode_use_intent,
    encode_use_item_intent,
};

pub use crate::world_object::{UseDisposition, decode_use_result, encode_use_result};

pub const CAPABILITY_ITEM_ROTATE_V1: u32 = 693;
pub const COMMAND_TYPE_ITEM_ROTATE: u32 = 6466;
// Outer tag and length, 40-byte placement with framing, and a uint64 revision.
pub const MAX_REQUEST_BYTES: usize = 55;
pub const MAX_REPLY_BYTES: usize = 2;

pub fn encode(target: &UseTarget) -> Result<Vec<u8>, WorldObjectError> {
    match target {
        UseTarget::WorldObject(target) if target.placement.len() == MAP_TARGET_BYTES => {
            encode_use_intent(target)
        }
        UseTarget::Item(handle) => Ok(encode_use_item_intent(*handle)),
        _ => Err(WorldObjectError::Malformed),
    }
}

pub fn decode(payload: &[u8]) -> Result<UseTarget, WorldObjectError> {
    if payload.len() > MAX_REQUEST_BYTES {
        return Err(WorldObjectError::LimitExceeded);
    }
    let intent = decode_use_intent_target(&[CAPABILITY_ITEM_VIEW_MOVE_V1], payload)?;
    if let UseTarget::WorldObject(target) = &intent.target
        && target.placement.len() != MAP_TARGET_BYTES
    {
        return Err(WorldObjectError::Malformed);
    }
    Ok(intent.target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_view::ItemHandle;
    use crate::world_object::WorldObjectTarget;

    #[test]
    fn generic_item_rotate_wire_golden_and_bounds() -> Result<(), &'static str> {
        let map = UseTarget::WorldObject(WorldObjectTarget {
            placement: vec![0x2a; 40],
            expected_revision: 7,
        });
        let mut golden = vec![0x0a, 44, 0x0a, 40];
        golden.extend([0x2a; 40]);
        golden.extend([0x10, 7]);
        assert_eq!(encode(&map), Ok(golden.clone()));
        assert_eq!(decode(&golden), Ok(map));
        let handle = UseTarget::Item(ItemHandle::new(42).ok_or("handle")?);
        assert_eq!(encode(&handle), Ok(vec![0x12, 2, 0x08, 42]));
        assert_eq!(decode(&[0x12, 2, 0x08, 42]), Ok(handle));
        assert!(decode(&[0; MAX_REQUEST_BYTES + 1]).is_err());
        assert!(decode(&[0x12, 2, 0x08, 42, 0x22, 0]).is_err());
        assert_eq!(encode_use_result(UseDisposition::Locked), Ok(vec![8, 11]));
        assert_eq!(decode_use_result(&[8, 11]), Ok(UseDisposition::Locked));
        Ok(())
    }
}
