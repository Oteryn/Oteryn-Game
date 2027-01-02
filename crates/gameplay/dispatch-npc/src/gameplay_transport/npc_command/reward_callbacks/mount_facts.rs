//! Advisory account facts for dialogue. Payment rechecks ownership under the grant lock.
use super::super::{NpcReadRefusal, catalogue, host::AdmissionRetryBudget};
use super::{NpcHost, NpcOwner, UseCommand, offers};
use crate::domain::appearance::{AccountUnlocks, AppearanceContent, EarnedCosmetics, UnlockFact};
use std::collections::BTreeMap;

pub(in crate::gameplay_transport::npc_command) async fn read_mounts<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    budget: &AdmissionRetryBudget<'_>,
) -> Result<BTreeMap<String, bool>, NpcReadRefusal> {
    let mut mounts = BTreeMap::new();
    let Some(actor) = admission.host.chat().engaged(command.game_session_id) else {
        return Ok(mounts);
    };
    {
        let runtime = admission.runtime.lock().await;
        let Some(npc) = runtime.npc_key(actor) else {
            return Ok(mounts);
        };
        for offer in offers::load(admission)
            .ok_or(NpcReadRefusal::Unavailable)?
            .iter()
        {
            if let Some(rule) = &offer.account_mount
                && offer.matches_npc(npc)
            {
                mounts.insert(rule.key.clone(), false);
            }
        }
    }
    if !mounts.is_empty() {
        let (_, content) = admission
            .host
            .appearance_context()
            .ok_or(NpcReadRefusal::Unavailable)?;
        let state =
            catalogue::read_earned(admission, command, budget, content.earned_grant_keys()).await?;
        let earned = EarnedCosmetics {
            content: &content,
            facts: &state.earned,
        };
        for (key, owned) in &mut mounts {
            if !content.mount_exists(key) {
                return Err(NpcReadRefusal::Unavailable);
            }
            *owned = earned.mount(key) == UnlockFact::Compatible;
        }
    }
    Ok(mounts)
}
