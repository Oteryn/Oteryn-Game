//! Core part of `gameplay_transport::character_info`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_protocol_oteryn::character_info::CharacterInfoOperation;
use oteryn_protocol_oteryn::character_info::CharacterInfoRefusal;
use oteryn_protocol_oteryn::character_info::CharacterTitle;
use oteryn_protocol_oteryn::character_info::PageRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharacterInfoReply {
    Payload(Vec<u8>),
    Refused(CharacterInfoRefusal),
    TitleIneligible(CharacterTitle),
    Rejected,
    Terminal(oteryn_protocol_oteryn::FoundationProtocolError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError;

pub fn decode(payload: &[u8]) -> Result<CharacterInfoOperation, DecodeError> {
    let (&tag, rest) = payload.split_first().ok_or(DecodeError)?;
    let page = |bytes: &[u8]| {
        let [a, b, limit] = bytes else {
            return Err(DecodeError);
        };
        PageRequest::new(u16::from_le_bytes([*a, *b]), *limit).ok_or(DecodeError)
    };
    let title = |raw| CharacterTitle::from_id(raw).ok_or(DecodeError);
    match (tag, rest) {
        (5, []) => Ok(CharacterInfoOperation::QueryPremium),
        (0, bytes) => Ok(CharacterInfoOperation::QuerySelf(page(bytes)?)),
        (1, bytes) if bytes.len() == 19 => {
            let mut character = [0; 16];
            character.copy_from_slice(&bytes[..16]);
            Ok(CharacterInfoOperation::QueryVisible {
                character,
                page: page(&bytes[16..])?,
            })
        }
        (2, [value]) => Ok(CharacterInfoOperation::Unlock(title(*value)?)),
        (3, [0]) => Ok(CharacterInfoOperation::Select(None)),
        (3, [value]) => Ok(CharacterInfoOperation::Select(Some(title(*value)?))),
        (4, id) if id.len() == 16 => {
            let mut character = [0; 16];
            character.copy_from_slice(id);
            Ok(CharacterInfoOperation::LookVisible { character })
        }
        _ => Err(DecodeError),
    }
}

pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}
