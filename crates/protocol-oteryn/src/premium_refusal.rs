//! Feature-specific detail for an authenticated Premium admission refusal.
//!
//! The detail is an optional field on `ProtocolError`, so older clients retain their generic
//! admission-refusal behaviour while newer clients can name the gated feature.

use super::{
    FoundationProtocolError as Error, ProtocolDisposition, decode_field_number,
    decode_protocol_error, push_bytes, push_scalar, read_singular_varint, read_varint, skip_field,
};

/// The Premium-gated feature that refused admission. Values are stable wire discriminants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum PremiumTriggerKind {
    PremiumOnlyChannel = 1,
}

impl PremiumTriggerKind {
    pub const ALL: [Self; 1] = [Self::PremiumOnlyChannel];

    fn from_wire(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::PremiumOnlyChannel),
            _ => None,
        }
    }
}

/// Encode the terminal generation-zero refusal emitted before admission closes the transport.
pub fn encode_premium_refusal(trigger: PremiumTriggerKind) -> Vec<u8> {
    let mut payload = Vec::new();
    push_scalar(
        &mut payload,
        1,
        u64::from(Error::AdmissionPremiumRequired.code()),
    );
    push_scalar(&mut payload, 2, ProtocolDisposition::TransportFatal as u64);
    push_scalar(&mut payload, 19, trigger as u64);
    let mut frame = vec![8, 14];
    push_bytes(&mut frame, 4, &payload);
    frame
}

/// Decode the optional feature detail, returning `None` for an ordinary protocol error.
pub fn decode_premium_refusal(payload: &[u8]) -> Result<Option<PremiumTriggerKind>, Error> {
    let base = decode_protocol_error(payload)?;
    let mut trigger = None;
    let mut cursor = 0;
    while cursor < payload.len() {
        let key = read_varint(payload, &mut cursor)?;
        let field = decode_field_number(key)?;
        let wire = (key & 7) as u8;
        if field == 19 {
            read_singular_varint(payload, &mut cursor, wire, &mut trigger)?;
        } else {
            skip_field(payload, &mut cursor, wire)?;
        }
    }
    let Some(trigger) = trigger else {
        return Ok(None);
    };
    if base.error_code != Error::AdmissionPremiumRequired.code()
        || base.disposition != ProtocolDisposition::TransportFatal
        || base.related_command_id != 0
        || base.expected_command_id != 0
        || base.expected_server_sequence != 0
    {
        return Err(Error::MalformedEnvelope);
    }
    PremiumTriggerKind::from_wire(trigger)
        .map(Some)
        .ok_or(Error::MalformedEnvelope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessageType, decode_wire_envelope};

    #[test]
    fn every_premium_trigger_round_trips() -> Result<(), Error> {
        for trigger in PremiumTriggerKind::ALL {
            let frame = encode_premium_refusal(trigger);
            let envelope = decode_wire_envelope(&frame)?;
            assert_eq!(envelope.message_type(), MessageType::ProtocolError);
            assert_eq!(decode_premium_refusal(envelope.payload())?, Some(trigger));
        }
        Ok(())
    }
}
