//! Crystal teleport_step_event.lua:26–227. Only a committed Player STEP can
//! consume this source-created action50001 Item. SQL work remains queued until
//! its immutable receipt is reconciled; cancellation never loses the ingress.

use crate::durability::creature_source_items::RottenPortalCallback;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::step::PendingStep;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::pos;
use oteryn_gameplay_encounters::bosses::rotten_blood::vemiath_think as vem;
use std::sync::Arc;

pub fn ready(steps: &[PendingStep], now: u64) -> Option<Arc<RottenPortalCallback>> {
    steps
        .iter()
        .find(|step| step.callback.due_us() <= now)
        .map(|step| Arc::clone(&step.callback))
}

pub async fn step_in(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    permit: &SpellLanePermit,
    actor: ExactActorRef,
    session: GameSessionId,
    committed: MovementPositionSnapshot,
    now: u64,
) {
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let advanced = &mut states.rotten_blood_callbacks.advanced;
        #[cfg(any(test, feature = "test-support"))]
        eprintln!(
            "SRX3_ROTTEN_PORTAL_STEP_INGRESS at={:?} active={:?} pending={}",
            committed.position(),
            advanced
                .active_portals
                .iter()
                .map(|p| p.position())
                .collect::<Vec<_>>(),
            advanced.steps.len()
        );
        let Some(source) = advanced
            .active_portals
            .iter()
            .find(|p| {
                p.position() == committed.position()
                    && !advanced
                        .steps
                        .iter()
                        .any(|s| s.callback.position() == p.position())
            })
            .cloned()
        else {
            return;
        };
        if advanced.portals.len() >= 32
            || advanced.steps.len() >= 8
            || advanced.massive.len() + 2 * advanced.steps.len() + 2 > oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::massive::MAX_PENDING
        {
            return;
        }
        let centre = pos(committed.position());
        let Ok(census) = runtime.positioned_actor_census() else {
            return;
        };
        let elders: Vec<_> = census
            .iter()
            .filter_map(|(candidate, at, player)| {
                (player.is_none()
                    && owner.host.near(centre, pos(at.position()), 15)
                    && runtime.companion_snapshot(*candidate).is_ok_and(|s| {
                        s.health > 0 && s.state.policy.definition_key == vem::ELDER_BLOODJAW_KEY
                    }))
                .then_some((*candidate, pos(at.position())))
            })
            .collect();
        if !elders.iter().any(|(_, at)| owner.host.near(centre, *at, 2)) {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("SRX3_ROTTEN_PORTAL_STEP_NO_NEAR_ELDER centre={centre:?} elders={elders:?}");
            return;
        }
        let Ok(callback) =
            source.from_committed_player_step(&runtime, actor, session, committed, now)
        else {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("SRX3_ROTTEN_PORTAL_STEP_SOURCE_REFUSED");
            return;
        };
        let callback = Arc::new(callback);
        advanced.steps.push(PendingStep {
            callback: Arc::clone(&callback),
            centre,
            elders: elders.into_iter().map(|(a, _)| a).collect(),
            actor,
            session,
        });
        advanced
            .portals
            .push(oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::portals::Pending::from_callback(callback));
        states.owner_wake.notify_one();
    }
    if let Err(error) = owner.resolve_rotten_portal_callbacks(permit).await {
        error.report();
    }
}
