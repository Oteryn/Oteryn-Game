//! Production combat SQL barriers used by the PostgreSQL liveness regressions.
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use std::cell::RefCell;
use std::task::Poll;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum CombatSql {
    SoulWar,
    PrimaryPvp,
    SplashPvp,
    TargetSession,
    TargetEquipment,
    PvpCommit,
}

thread_local! {
    static CHECKS: RefCell<Option<(ExactActorRef, Vec<CombatSql>)>> = const { RefCell::new(None) };
}

pub(in crate::gameplay_transport) fn arm(actor: ExactActorRef, points: &[CombatSql]) {
    CHECKS.with(|checks| *checks.borrow_mut() = Some((actor, points.to_vec())));
}

pub(in crate::gameplay_transport) fn assert_checked() {
    CHECKS.with(|checks| {
        let checks = checks.borrow_mut().take();
        assert!(
            matches!(checks, Some((_, ref points)) if points.is_empty()),
            "unreached combat SQL barriers: {checks:?}"
        );
    });
}

pub(in crate::gameplay_transport) async fn check(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    point: CombatSql,
) {
    let actor = CHECKS.with(|checks| {
        let mut checks = checks.borrow_mut();
        let (actor, points) = checks.as_mut()?;
        let index = points.iter().position(|candidate| *candidate == point)?;
        points.remove(index);
        Some(*actor)
    });
    if let Some(actor) = actor {
        let mut position = std::pin::pin!(owner.observe_actor_position(actor));
        std::future::poll_fn(|cx| {
            assert!(
                matches!(position.as_mut().poll(cx), Poll::Ready(Some(_))),
                "the position observer cannot read during {point:?}"
            );
            Poll::Ready(())
        })
        .await;
    }
}
