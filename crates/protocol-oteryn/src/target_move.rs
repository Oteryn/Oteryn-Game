//! TARGET-MOVE-1: bounded server walking, stop, turn and visible-entity follow.
use crate::world_spatial::{ActorPosition, StepDirection, WorldSpatialError};
use crate::world_spatial_entities::EntityRef;

pub const CAPABILITY_TARGET_MOVE_V1: u32 = 64;
pub const COMMAND_TYPE_TARGET_MOVE_INTENT: u32 = 81;
pub const COMMAND_TYPE_FOLLOW_STATE: u32 = 6371;
pub const MAX_TARGET_MOVE_BYTES: usize = 48;
pub const STATE_DOMAIN_TARGET_MOVE: u32 = 105;
pub const TARGET_MOVE_OUTCOME_DELTA_TYPE: u32 = 1;

/// Why a server-owned target route ended before reaching its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TargetMoveOutcomeReason {
    Blocked = 1,
    Unreachable = 2,
    TargetGone = 3,
    Interrupted = 4,
}

/// Canonical additive target-route terminal outcome payload.
#[must_use]
pub fn encode_target_move_outcome(reason: TargetMoveOutcomeReason) -> Vec<u8> {
    vec![0x08, reason as u8]
}

pub fn decode_target_move_outcome(
    payload: &[u8],
) -> Result<TargetMoveOutcomeReason, WorldSpatialError> {
    if payload.len() != 2 || payload[0] != 0x08 {
        return Err(WorldSpatialError::Malformed);
    }
    match payload[1] {
        1 => Ok(TargetMoveOutcomeReason::Blocked),
        2 => Ok(TargetMoveOutcomeReason::Unreachable),
        3 => Ok(TargetMoveOutcomeReason::TargetGone),
        4 => Ok(TargetMoveOutcomeReason::Interrupted),
        _ => Err(WorldSpatialError::Malformed),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetMoveIntent {
    Walk(ActorPosition),
    Stop,
    Turn(StepDirection),
    Follow(EntityRef),
}

/// Canonical client encoding of the existing movement oneof.
pub fn encode_target_move_intent(intent: TargetMoveIntent) -> Result<Vec<u8>, WorldSpatialError> {
    let (tag, field) = match intent {
        TargetMoveIntent::Stop => return Ok(vec![0x10, 1]),
        TargetMoveIntent::Walk(position) => {
            (0x0a, crate::world_spatial::encode_position(&position))
        }
        TargetMoveIntent::Turn(direction) => {
            if direction.is_diagonal() {
                return Err(WorldSpatialError::Malformed);
            }
            (0x1a, crate::world_spatial::encode_step_intent(direction))
        }
        TargetMoveIntent::Follow(target) => (
            0x22,
            crate::attack::encode_attack_target_intent(Some(&target))
                .map_err(|_| WorldSpatialError::Malformed)?,
        ),
    };
    let mut output = vec![
        tag,
        u8::try_from(field.len()).map_err(|_| WorldSpatialError::LimitExceeded)?,
    ];
    output.extend_from_slice(&field);
    if output.len() > MAX_TARGET_MOVE_BYTES {
        return Err(WorldSpatialError::LimitExceeded);
    }
    Ok(output)
}

/// Exactly one protobuf oneof: cell (1), stop=true (2), step direction (3), entity (4).
pub fn decode_target_move_intent(payload: &[u8]) -> Result<TargetMoveIntent, WorldSpatialError> {
    use crate::charm_wire::{read_bytes, read_varint};
    if payload.len() > MAX_TARGET_MOVE_BYTES {
        return Err(WorldSpatialError::LimitExceeded);
    }
    let malformed = || WorldSpatialError::Malformed;
    let mut cursor = 0;
    let tag = read_varint(payload, &mut cursor).map_err(|_| malformed())?;
    let intent = match tag {
        0x0a => TargetMoveIntent::Walk(crate::world_spatial::decode_position(
            read_bytes(payload, &mut cursor).map_err(|_| malformed())?,
        )?),
        0x10 if read_varint(payload, &mut cursor).map_err(|_| malformed())? == 1 => {
            TargetMoveIntent::Stop
        }
        0x1a => {
            let direction = crate::world_spatial::decode_step_intent(
                read_bytes(payload, &mut cursor).map_err(|_| malformed())?,
            )?;
            if direction.is_diagonal() {
                return Err(malformed());
            }
            TargetMoveIntent::Turn(direction)
        }
        0x22 => TargetMoveIntent::Follow(
            crate::attack::decode_attack_target_intent(
                read_bytes(payload, &mut cursor).map_err(|_| malformed())?,
            )
            .map_err(|_| malformed())?
            .ok_or_else(malformed)?,
        ),
        _ => return Err(malformed()),
    };
    if cursor != payload.len() {
        return Err(malformed());
    }
    Ok(intent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn target_move_strict_oneof_and_bounds() {
        assert_eq!(
            decode_target_move_intent(&[16, 1]),
            Ok(TargetMoveIntent::Stop)
        );
        assert_eq!(
            decode_target_move_intent(&[26, 2, 8, 4]),
            Ok(TargetMoveIntent::Turn(StepDirection::West))
        );
        for bytes in [
            vec![],
            vec![16, 0],
            vec![16, 1, 16, 1],
            vec![26, 2, 8, 5],
            vec![34, 0],
            vec![40, 1],
            vec![0; 49],
        ] {
            assert!(decode_target_move_intent(&bytes).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn terminal_outcome_reasons_round_trip() {
        for reason in [
            TargetMoveOutcomeReason::Blocked,
            TargetMoveOutcomeReason::Unreachable,
            TargetMoveOutcomeReason::TargetGone,
            TargetMoveOutcomeReason::Interrupted,
        ] {
            assert_eq!(
                decode_target_move_outcome(&encode_target_move_outcome(reason)),
                Ok(reason)
            );
        }
        for malformed in [
            &[][..],
            &[0x08][..],
            &[0x08, 0][..],
            &[0x08, 5][..],
            &[0x10, 1][..],
        ] {
            assert!(decode_target_move_outcome(malformed).is_err());
        }
    }
}

#[cfg(test)]
mod client_encoding_tests {
    use super::*;
    #[test]
    fn canonical_client_intents_round_trip() -> Result<(), WorldSpatialError> {
        for intent in [
            TargetMoveIntent::Stop,
            TargetMoveIntent::Turn(StepDirection::North),
            TargetMoveIntent::Turn(StepDirection::West),
            TargetMoveIntent::Walk(ActorPosition {
                x: i32::MIN,
                y: i32::MAX,
                floor: 15,
            }),
            TargetMoveIntent::Follow(EntityRef {
                identity: [1; 16],
                generation: u64::MAX,
            }),
        ] {
            assert_eq!(
                decode_target_move_intent(&encode_target_move_intent(intent)?),
                Ok(intent)
            );
        }
        assert!(
            encode_target_move_intent(TargetMoveIntent::Follow(EntityRef {
                identity: [1; 16],
                generation: 0
            }))
            .is_err()
        );
        Ok(())
    }
}
