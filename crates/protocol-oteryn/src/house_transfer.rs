//! HOUSE-TRANSFER-1: bounded scope-changing command and post-commit acknowledgement.
use crate::charm_wire::CyclopediaWireError as Error;
use crate::charm_wire::{
    push_message_field as bytes, push_varint_field as scalar, read_bytes, read_varint, set_once,
};

pub const CAPABILITY_HOUSE_TRANSFER_V1: u32 = 86;
pub const COMMAND_TYPE_HOUSE_TRANSFER: u32 = 102;
pub const STATE_DOMAIN_HOUSE_SCOPE: u32 = 51;
pub const MAX_INTENT_BYTES: usize = 540;
pub const MAX_ACK_BYTES: usize = 2048;

/// The client names no destination generation, Channel or selected capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseTransferIntent {
    pub exit: bool,
    pub house: String,
}

/// Immutable committed result; current authority must be checked separately on recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseTransferAck {
    pub transfer: [u8; 16],
    pub session: [u8; 16],
    pub world: [u8; 16],
    /// Recorded origin; the destination is this Channel exactly when `house` is absent.
    pub channel: [u8; 16],
    pub house: Option<String>,
    pub scope_generation: u64,
    pub connection_generation: u64,
    pub lease_generation: u64,
    pub selection: Vec<u32>,
    pub position: [i32; 3],
}

/// Field 13 of HouseTransferAckV1, sent by itself on a rejected CommandResult.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HouseTransferRefusal {
    Unavailable = 1,
    InvalidIntent = 2,
    NotAtEntrance = 3,
    NoAccess = 4,
    InCombat = 5,
    Busy = 6,
    HouseClosed = 7,
    NoRoom = 8,
    CapabilityRequired = 9,
}

impl HouseTransferRefusal {
    pub const fn encode(self) -> [u8; 2] {
        [13 << 3, self as u8]
    }
}

pub fn decode_house_transfer_refusal(body: &[u8]) -> Option<HouseTransferRefusal> {
    use HouseTransferRefusal::*;
    let [104, code] = body else {
        return None;
    };
    Some(match code {
        1 => Unavailable,
        2 => InvalidIntent,
        3 => NotAtEntrance,
        4 => NoAccess,
        5 => InCombat,
        6 => Busy,
        7 => HouseClosed,
        8 => NoRoom,
        9 => CapabilityRequired,
        _ => return None,
    })
}

fn house(value: &[u8]) -> Result<String, Error> {
    let text = std::str::from_utf8(value).map_err(|_| Error::Malformed)?;
    let suffix = text
        .strip_prefix("oteryn:content.house.")
        .filter(|s| !s.is_empty())
        .ok_or(Error::Malformed)?;
    if value.len() > 512
        || !suffix
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    {
        return Err(Error::Malformed);
    }
    Ok(text.to_owned())
}

pub fn decode_house_transfer_intent(body: &[u8]) -> Result<HouseTransferIntent, Error> {
    if body.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut cursor, mut direction, mut key) = (0, None, None);
    while cursor < body.len() {
        match read_varint(body, &mut cursor)? {
            8 => set_once(&mut direction, read_varint(body, &mut cursor)?)?,
            18 => set_once(&mut key, house(read_bytes(body, &mut cursor)?)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    let exit = match direction {
        Some(1) => false,
        Some(2) => true,
        _ => return Err(Error::Malformed),
    };
    Ok(HouseTransferIntent {
        exit,
        house: key.ok_or(Error::Malformed)?,
    })
}

/// Every successful encoding includes the full selection.
pub fn encode_house_transfer_ack(ack: &HouseTransferAck) -> Result<Vec<u8>, Error> {
    for id in [ack.transfer, ack.session, ack.world, ack.channel] {
        if id[6] >> 4 != 7 || id[8] & 0xc0 != 0x80 {
            return Err(Error::Malformed);
        }
    }
    if ack.scope_generation == 0
        || ack.connection_generation == 0
        || ack.lease_generation == 0
        || ack.selection.len() > crate::MAX_CAPABILITY_COUNT
        || ack.selection.windows(2).any(|v| v[0] >= v[1])
        || ack
            .selection
            .binary_search(&CAPABILITY_HOUSE_TRANSFER_V1)
            .is_err()
    {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    for (tag, id) in [
        (1, ack.transfer),
        (2, ack.session),
        (3, ack.world),
        (4, ack.channel),
    ] {
        bytes(&mut out, tag, &id);
    }
    if let Some(key) = &ack.house {
        house(key.as_bytes())?;
        bytes(&mut out, 5, key.as_bytes());
    }
    scalar(&mut out, 6, ack.scope_generation);
    scalar(&mut out, 7, ack.connection_generation);
    scalar(&mut out, 8, ack.lease_generation);
    for id in &ack.selection {
        scalar(&mut out, 9, u64::from(*id));
    }
    for (tag, coordinate) in [
        (10, ack.position[0]),
        (11, ack.position[1]),
        (12, ack.position[2]),
    ] {
        let encoded = (i64::from(coordinate) << 1) ^ (i64::from(coordinate) >> 63);
        scalar(&mut out, tag, encoded as u64);
    }
    if out.len() > MAX_ACK_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}

fn take_varint(input: &mut &[u8]) -> Result<u64, Error> {
    let mut value = 0;
    for shift in (0..70).step_by(7) {
        let (&byte, rest) = input.split_first().ok_or(Error::Malformed)?;
        *input = rest;
        if shift == 63 && byte > 1 {
            return Err(Error::Malformed);
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Malformed)
}
fn take_bytes<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let len = usize::try_from(take_varint(input)?).map_err(|_| Error::Malformed)?;
    let value = input.get(..len).ok_or(Error::Malformed)?;
    *input = &input[len..];
    Ok(value)
}

/// Strict inverse of [`encode_house_transfer_ack`].
pub fn decode_house_transfer_ack(mut input: &[u8]) -> Result<HouseTransferAck, Error> {
    if input.len() > MAX_ACK_BYTES {
        return Err(Error::LimitExceeded);
    }
    let mut ids = [None; 4];
    let mut house = None;
    let mut values = [None; 6];
    let mut selection = Vec::new();
    while !input.is_empty() {
        let tag = take_varint(&mut input)?;
        match tag {
            10 | 18 | 26 | 34 => {
                let slot = &mut ids[(tag / 8 - 1) as usize];
                if slot.is_some() {
                    return Err(Error::Malformed);
                }
                *slot = Some(
                    take_bytes(&mut input)?
                        .try_into()
                        .map_err(|_| Error::Malformed)?,
                );
            }
            42 => {
                if house.is_some() {
                    return Err(Error::Malformed);
                }
                house = Some(
                    std::str::from_utf8(take_bytes(&mut input)?)
                        .map_err(|_| Error::Malformed)?
                        .to_owned(),
                );
            }
            48 | 56 | 64 | 80 | 88 | 96 => {
                let index = match tag {
                    48 => 0,
                    56 => 1,
                    64 => 2,
                    80 => 3,
                    88 => 4,
                    _ => 5,
                };
                if values[index].is_some() {
                    return Err(Error::Malformed);
                }
                values[index] = Some(take_varint(&mut input)?);
            }
            72 => {
                if selection.len() == crate::MAX_CAPABILITY_COUNT {
                    return Err(Error::LimitExceeded);
                }
                selection
                    .push(u32::try_from(take_varint(&mut input)?).map_err(|_| Error::Malformed)?);
            }
            _ => return Err(Error::Malformed),
        }
    }
    let coordinate = |index: usize| -> Result<i32, Error> {
        let value = values[index].ok_or(Error::Malformed)?;
        let value = u32::try_from(value).map_err(|_| Error::Malformed)?;
        Ok(((value >> 1) as i32) ^ -((value & 1) as i32))
    };
    let ack = HouseTransferAck {
        transfer: ids[0].ok_or(Error::Malformed)?,
        session: ids[1].ok_or(Error::Malformed)?,
        world: ids[2].ok_or(Error::Malformed)?,
        channel: ids[3].ok_or(Error::Malformed)?,
        house,
        scope_generation: values[0].ok_or(Error::Malformed)?,
        connection_generation: values[1].ok_or(Error::Malformed)?,
        lease_generation: values[2].ok_or(Error::Malformed)?,
        selection,
        position: [coordinate(3)?, coordinate(4)?, coordinate(5)?],
    };
    encode_house_transfer_ack(&ack)?;
    Ok(ack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn house_transfer_intent_refuses_unknown_duplicate_and_oversized_input() {
        let mut body = vec![8, 1];
        bytes(&mut body, 2, b"oteryn:content.house.test");
        assert_eq!(
            decode_house_transfer_intent(&body).map(|v| v.exit),
            Ok(false)
        );
        let mut duplicate = body.clone();
        duplicate.extend([8, 2]);
        assert!(decode_house_transfer_intent(&duplicate).is_err());
        body[1] = 3;
        assert!(decode_house_transfer_intent(&body).is_err());
        assert!(decode_house_transfer_intent(&vec![0; MAX_INTENT_BYTES + 1]).is_err());
        assert!(decode_house_transfer_intent(&[]).is_err());
    }
}
