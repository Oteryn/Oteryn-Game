//! Original command identity carried by the negotiated shop and bed receipt queries.
use crate::GameSessionId;
use std::num::NonZeroU64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceiptKey {
    pub original_session: GameSessionId,
    pub original_command_id: NonZeroU64,
}

impl ReceiptKey {
    pub(crate) fn encode(self, variant: u8) -> [u8; 25] {
        let mut bytes = [variant; 25];
        bytes[1..17].copy_from_slice(self.original_session.as_bytes());
        bytes[17..].copy_from_slice(&self.original_command_id.get().to_be_bytes());
        bytes
    }

    pub(crate) fn decode(bytes: &[u8], variant: u8) -> Option<Self> {
        let [tag, key @ ..] = bytes else {
            return None;
        };
        if *tag != variant {
            return None;
        }
        let (session, command) = key.split_at_checked(16)?;
        Some(Self {
            original_session: GameSessionId::decode(session).ok()?,
            original_command_id: NonZeroU64::new(u64::from_be_bytes(command.try_into().ok()?))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{npc_shop, server_modal};

    #[test]
    fn receipt_requests_reject_extra_bytes_zero_ordinal_and_the_other_variant()
    -> Result<(), &'static str> {
        let key = ReceiptKey {
            original_session: GameSessionId::decode(&[
                1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
            ])
            .map_err(|_| "test session")?,
            original_command_id: NonZeroU64::new(42).ok_or("test ordinal")?,
        };
        let shop = npc_shop::encode_receipt_query(key);
        let bed = server_modal::encode_bed_receipt_query(key);
        assert_eq!(npc_shop::decode_receipt_query(&shop), Some(key));
        assert_eq!(server_modal::decode_bed_receipt_query(&bed), Some(key));
        assert_eq!(npc_shop::decode_receipt_query(&bed), None);
        assert_eq!(server_modal::decode_bed_receipt_query(&shop), None);
        for (encoded, decode) in [
            (
                shop,
                npc_shop::decode_receipt_query as fn(&[u8]) -> Option<ReceiptKey>,
            ),
            (bed, server_modal::decode_bed_receipt_query),
        ] {
            assert_eq!(decode(&encoded[..24]), None);
            let mut trailing = encoded.to_vec();
            trailing.push(0);
            assert_eq!(decode(&trailing), None);
            trailing.pop();
            trailing[17..].fill(0);
            assert_eq!(decode(&trailing), None);
            trailing[1..17].fill(0);
            trailing[24] = 42;
            assert_eq!(decode(&trailing), None);
        }
        assert!(npc_shop::decode_npc_shop_intent_for(&shop, true).is_err());
        assert!(server_modal::decode_query(&bed).is_err());
        Ok(())
    }
}
