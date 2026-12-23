use super::{StepDirection, StepDisposition, TestResult, player_health};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, actor_spell::player_field::FIELD_RESTAGE_BUSY_LANE,
    connection::AdmittedSession, field_removal::faults,
};
use oteryn_gameplay_characters::soul::SoulKillHook;

pub(super) async fn assert_waits_for_damage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: ExactActorRef,
    session: GameSessionId,
    damage: u32,
) -> TestResult {
    let before = {
        let (runtime, mut states) = owner.runtime_with_spell_states().await;
        let state = states.get_mut(&runtime, target, session).ok_or("victim")?;
        assert!(state.character_facts().max_soul > 0);
        state
            .restore_bed_rest([0; 4], owner.owner_now().get())
            .ok_or("spent soul")?;
        assert!(state.soul_window().is_none());
        state.vitals().health
    };
    owner.root.await_ready().await?;
    let mut lost_ack = faults::arm(faults::PLAYER, true);
    // STEP drains its publication through the lane, which would install the damage at once.
    // The busy-lane seam keeps the committed receipt parked for the reward below.
    let (step, _) = FIELD_RESTAGE_BUSY_LANE
        .scope(
            (),
            owner.ordinary_paced_step(target, session, StepDirection::West, None, None),
        )
        .await;
    assert_eq!(step.disposition, StepDisposition::Moved);
    assert_eq!(
        lost_ack.try_recv(),
        Ok(()),
        "damage committed before its receipt was lost"
    );
    assert_eq!(player_health(owner, target, session).await?, before);

    let character = admitted.item_fence.ok_or("victim item fence")?.character_id;
    owner
        .states
        .soul_kills
        .mark([(character, SoulKillHook::OpenWindow { seconds: 240 })]);
    owner.apply_soul_kills(target, session).await;
    {
        let (runtime, states) = owner.runtime_with_spell_states().await;
        assert!(
            states
                .get(&runtime, target, session)
                .ok_or("victim")?
                .soul_window()
                .is_none()
        );
    }
    drop(owner.spell_lane_permit().await?);
    assert_eq!(
        player_health(owner, target, session).await?,
        before - damage
    );
    owner.apply_soul_kills(target, session).await;
    let (runtime, states) = owner.runtime_with_spell_states().await;
    assert!(
        states
            .get(&runtime, target, session)
            .ok_or("victim")?
            .soul_window()
            .is_some()
    );
    Ok(())
}
