//! Crystal 201189f player.cpp:6584-6607,12932-12936: stack-40 XP and weapon
//! points use the existing kill owner; all other Soulpit stacks grant neither.

use crate::domain::soulpit::SoulpitStack;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use crate::gameplay_transport::soulpit::runtime::SoulpitBossReward;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use sha2::{Digest, Sha256};
use std::ops::Deref;

/// Crystal player.cpp:6584-6607,12932-12936: only the non-summon stack-40 kill
/// awards 1500 weapon points. It uses this existing proficiency owner and its normal
/// contributor window, current equipment, daily bonus, duplicate and checkpoint rules.
pub fn credit_soulpit_weapon_proficiency(
    owner: &mut oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::WeaponProficiencyDispatch,
    reward: &SoulpitBossReward,
    session: GameSessionId,
    contributor: crate::domain::weapon_proficiency::ProficiencyKillContributor<'_>,
    daily_streak: u32,
) -> Option<u32> {
    if reward.death.tag.stack != crate::domain::soulpit::SoulpitStack::Boss
        || reward.death.tag.is_summon
        || !reward.death.damage_shares.iter().any(|share| {
            share.session == Some(session)
                && share.total > 0
                && share.last_damage_at_ms == Some(contributor.last_damage_at_ms)
        })
    {
        return None;
    }
    let roll = Sha256::new()
        .chain_update(b"oteryn:daily-proficiency:v2\0")
        .chain_update(reward.occurrence)
        .chain_update(session.as_bytes())
        .finalize();
    let roll = (u16::from_be_bytes([roll[0], roll[1]]) % 100) as u8;
    owner.dispatch_kill(oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::KillDispatch {
        death_occurrence: reward.occurrence,
        death_at_ms: reward.death_at_ms,
        creature_is_summon: false,
        points: oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::daily_proficiency_points(Some(1500), daily_streak, roll),
        contributor,
    })
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    #[allow(clippy::result_unit_err)]
    pub async fn settle_soulpit_boss_rewards(&self, reward: &SoulpitBossReward) -> Result<(), ()> {
        if reward.death.tag.stack != SoulpitStack::Boss || reward.death.tag.is_summon {
            return Err(());
        }
        {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            if runtime.soulpit_variant(reward.death.actor) != Some(reward.death.tag) {
                return Err(());
            }
        }
        // The lethal callback froze equipment and party facts in this same native queue.
        // Drain before the lifecycle can retire the actor or return its participants.
        let Some(session) = reward
            .death
            .damage_shares
            .iter()
            .find_map(|share| share.session)
        else {
            return Ok(());
        };
        match self.host.drain_kill_rewards(session).await {
            DrainOutcome::Drained => Ok(()),
            DrainOutcome::Deferred => Err(()),
        }
    }
}
