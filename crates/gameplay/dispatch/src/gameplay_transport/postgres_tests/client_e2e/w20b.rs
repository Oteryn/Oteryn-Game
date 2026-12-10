use super::super::source_boss_handoff_fixtures::with_client_peer;
use super::{
    AdmittedSession, Case, ComposedFreshAdmission, FreshAdmissionAuthority, Harness, NonZeroU32,
    TestResult, actor_spell::SpellCastDisposition, id, run_case,
};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, last_position::AdmissionPosition,
};
use oteryn_dev_client::client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_protocol_oteryn::world_clock::CAPABILITY_WORLD_LIGHT_V1;
use std::time::Duration;

#[test]
fn client_e2e_w20b_light_cast_and_cooldown_refusal() -> TestResult {
    run_case(
        "client_e2e_w20b_light_cast_and_cooldown_refusal",
        Case::ClientLight,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    light: NonZeroU32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("light caster")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "light caster fence")?
        .ok_or("current light caster fence")?;
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 7, CAPABILITY_WORLD_LIGHT_V1],
    )
    .ok_or("world light capabilities")?;
    let stored_mana = || {
        sqlx::query_scalar::<_, i32>(
            "SELECT mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).to_vec())
    };
    with_client_peer(owner, admitted, async |mut peer| {
        let own_light = |peer: &oteryn_session::Session<_>| {
            peer.visible_appearances()
                .into_iter()
                .find(|entry| entry.entity.entity.identity == actor.placement_identity())
                .map(|entry| entry.light)
        };
        assert_eq!(own_light(&peer), Some(None));
        let before = peer.actor_vitals().ok_or("caster vitals")?.mana;
        assert_eq!(
            stored_mana().fetch_one(&h.pool).await?,
            i32::try_from(before)?
        );
        let mut feedback = SpellFeedback::default();
        assert_eq!(
            cast_selected(&mut peer, &mut feedback, light, false)
                .await?
                .disposition,
            SpellCastDisposition::Cast
        );
        assert_eq!(feedback.text(), Some("Spell cast"));
        peer.service_liveness(Duration::from_millis(250)).await?;
        assert_eq!(own_light(&peer), Some(Some((8, 215))));
        let after = peer.actor_vitals().ok_or("paid light")?.mana;
        assert_eq!(before - after, 20);
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        assert_eq!(
            stored_mana().fetch_one(&h.pool).await?,
            i32::try_from(after)?
        );

        assert_eq!(
            cast_selected(&mut peer, &mut feedback, light, false)
                .await?
                .disposition,
            SpellCastDisposition::CoolingDown
        );
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(own_light(&peer), Some(Some((8, 215))));
        assert_eq!(
            peer.actor_vitals().ok_or("caster after refusal")?.mana,
            after
        );
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        assert_eq!(
            stored_mana().fetch_one(&h.pool).await?,
            i32::try_from(after)?
        );
        Ok(())
    })
    .await?;
    Ok(())
}
