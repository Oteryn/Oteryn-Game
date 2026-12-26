//! First-species points go through the existing Charm balance and Character revision lane.
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{ChannelRuntimeV1, RewardDamageShare};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::echo_warden::rewards::EchoDeathReward;

pub(in crate::gameplay_transport) fn capture_recipients(
    runtime: &ChannelRuntimeV1,
    stars: u8,
    damage: &[RewardDamageShare],
) -> EchoDeathReward {
    // DamageLedger already attributes player summons to their Character master. Only
    // participants still bound at death are included; there is no damage-percentage gate.
    let recipients = runtime
        .positioned_actor_census()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(actor, _, session)| {
            let session = session?;
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            damage
                .iter()
                .any(|share| {
                    share.character == lease.character_id()
                        && share.total > 0
                        && share.session == Some(session)
                        && share.lease_generation == Some(lease.generation())
                })
                .then_some(CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session,
                    actor,
                })
        })
        .collect();
    EchoDeathReward { stars, recipients }
}
