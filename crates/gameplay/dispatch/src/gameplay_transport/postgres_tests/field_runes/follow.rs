use super::{StepDirection, StepDisposition, TestResult, debug};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, actor_spell::field_step_ingress::FIELD_STEP_READ,
    paced_movement::MovementWitness,
};
use std::{cell::Cell, sync::Arc, time::Duration};
use tokio::sync::Notify;

pub(super) async fn assert_retired_target_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mover: ExactActorRef,
    session: GameSessionId,
    target_session: GameSessionId,
) -> TestResult {
    let (target, target_position, origin) = {
        let (runtime, states) = owner.runtime_with_spell_states().await;
        let target = states
            .actors
            .iter()
            .find(|(_, session, _)| *session == target_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("follow target")?;
        (
            target,
            runtime.read_actor_position(target).map_err(debug)?,
            runtime.read_actor_position(mover).map_err(debug)?,
        )
    };
    let reached = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let step = FIELD_STEP_READ.scope(
        Cell::new(Some((Arc::clone(&reached), Arc::clone(&resume)))),
        owner.ordinary_paced_step(
            mover,
            session,
            StepDirection::West,
            Some(origin),
            Some(MovementWitness::Follow(target, target_position)),
        ),
    );
    tokio::pin!(step);
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::select! {
            () = reached.notified() => {}
            result = &mut step => return Err(format!(
                "follow ended before the detached field read: {result:?}"
            ).into()),
        }
        owner
            .runtime
            .lock()
            .await
            .remove_terminal_session(target_session, target)
            .map_err(debug)?;
        resume.notify_one();
        assert_eq!(step.await.0.disposition, StepDisposition::Rejected);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(mover)
                .map_err(debug)?,
            origin
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await?
}
