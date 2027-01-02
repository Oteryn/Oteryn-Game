use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{CommandStatus, actor_spell::MANA_SHIELD_WITH_MAXIMUM};

pub(in super::super) async fn route(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    payload: &[u8],
) -> Dispatch {
    if (payload.is_empty() || payload == MANA_SHIELD_WITH_MAXIMUM)
        && let Some((amount, maximum)) = authority.mana_shield_remaining(admitted).await
    {
        let mut bytes = amount.to_le_bytes().to_vec();
        if payload == MANA_SHIELD_WITH_MAXIMUM {
            bytes.extend_from_slice(&maximum.to_le_bytes());
        }
        Dispatch::Reply(CommandStatus::Accepted, bytes)
    } else {
        Dispatch::Reply(CommandStatus::Rejected, Vec::new())
    }
}
