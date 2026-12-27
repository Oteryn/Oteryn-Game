//! Registers the Wheel page of `oteryn-gameplay-dispatch-progression`. The Gift of Life status
//! recovers the vitals of an actor and stays here.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_gameplay_dispatch_progression::gameplay_transport::wheel_presentation;
use oteryn_protocol_oteryn::wheel_presentation as wire;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: AdmittedSession,
    r: wire::Request,
) -> Option<Vec<u8>> {
    wheel_presentation::execute(&owner.progression(), a, r).await
}

pub(super) async fn gift_status(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Result<Option<[u8; wire::GIFT_OF_LIFE_STATUS_BYTES]>, ()> {
    let Some(actor) = admitted.runtime_actor else {
        return Ok(None);
    };
    let Some((stage, remaining)) = gift_status_snapshot(owner, admitted).await else {
        return Ok(None);
    };
    let session = admitted.game_session_id;
    let needs_stage = |stage| stage == 0 && owner.wheel_has_current_allocation(session);
    let (stage, remaining) = if let Some(remaining) = remaining
        && !needs_stage(stage)
    {
        (stage, remaining)
    } else {
        // Join may have missed either read. Keep the command outstanding when
        // the owner cannot establish the answer within its foreground budget.
        let generation = Some(admitted.continuity.connection_generation);
        let budget =
            super::task_board::host::AdmissionRetryBudget::for_foreground_command(owner.root)
                .map_err(|_| ())?;
        let recovered = budget
            .retry_unavailable(async || {
                let unavailable = super::task_board::host::AdmissionRefusal::Unavailable;
                let Some((stage, remaining)) = gift_status_snapshot(owner, admitted).await else {
                    return Ok(None);
                };
                if needs_stage(stage)
                    && !owner
                        .refresh_wheel_vitals_for_transport(actor, session, generation)
                        .await
                {
                    return Err(unavailable);
                }
                if remaining.is_none()
                    && !owner
                        .load_wheel_gift_for_transport(actor, session, generation)
                        .await
                {
                    return Err(unavailable);
                }
                let Some((stage, remaining)) = gift_status_snapshot(owner, admitted).await else {
                    return Ok(None);
                };
                Ok(Some((stage, remaining.ok_or(unavailable)?)))
            })
            .await
            .map_err(|_| ())?;
        let Some(recovered) = recovered else {
            return Ok(None);
        };
        recovered
    };
    let mut result = [stage; wire::GIFT_OF_LIFE_STATUS_BYTES];
    result[1..].copy_from_slice(&remaining.div_ceil(1000).to_le_bytes());
    Ok(Some(result))
}

async fn gift_status_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Option<(u8, Option<u64>)> {
    let runtime = owner.runtime.lock().await;
    if !super::task_board::host::actor_is_current(&runtime, admitted) {
        return None;
    }
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor?;
    let session = admitted.game_session_id;
    if !states.current_cooldown_transport(actor, session, admitted.continuity.connection_generation)
    {
        return None;
    }
    let state = states.get(&runtime, actor, session)?;
    let now = owner.owner_now().get();
    let stage = state.wheel_gift_stage(now);
    let remaining = if stage == 0 {
        Some(0)
    } else {
        state
            .wheel_gift_save(now, true)
            .map(|(_, remaining)| remaining)
    };
    Some((stage, remaining))
}

macro_rules! authority_methods {
    () => {
        fn wheel_gift_status(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Result<Option<[u8; 9]>, ()>> {
            async { Ok(None) }
        }
        fn wheel_presentation_available(&self) -> bool {
            false
        }
        fn wheel_presentation_query(
            &self,
            _a: $crate::gameplay_transport::connection::AdmittedSession,
            _r: oteryn_protocol_oteryn::wheel_presentation::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn wheel_gift_status(
            &self,
            admitted: connection::AdmittedSession,
        ) -> Result<Option<[u8; 9]>, ()> {
            wheel_presentation::gift_status(self, admitted).await
        }

        fn wheel_presentation_available(&self) -> bool {
            self.wheel_ruleset.as_ref().is_some_and(|r| {
                self.premium_coordinator.is_some()
                    && oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
                        .is_ok_and(|d| d.revision() == r.revision())
            })
        }
        async fn wheel_presentation_query(
            &self,
            a: connection::AdmittedSession,
            r: oteryn_protocol_oteryn::wheel_presentation::Request,
        ) -> Option<Vec<u8>> {
            wheel_presentation::execute(self, a, r).await
        }
    };
}
pub(super) use composed_methods;
