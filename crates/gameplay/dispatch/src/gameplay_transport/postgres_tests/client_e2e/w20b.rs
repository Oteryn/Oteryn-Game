use super::super::{
    client_e2e_runtime as support, client_e2e_wait::checkpoint_positions,
    death_ml_loss_composed_fixtures::current_fence,
    srx3_native_source_cast_fixtures::NativeOwnerClock,
};
use super::{
    AdmittedSession, Case, ComposedFreshAdmission, FreshAdmissionAuthority, Harness, NonZeroU32,
    TestResult, actor_spell::SpellCastDisposition, id, run_case,
};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, last_position::AdmissionPosition,
    world_spatial::LIGHT_UPDATE_INTERVAL_MS,
};
use oteryn_dev_client::client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_protocol_oteryn::world_clock::CAPABILITY_WORLD_LIGHT_V1;
use std::time::Duration;

// The pinned player-spells catalogue gives utevo lux level 6 and colour 215.
const LIGHT_APPEARANCE: Option<Option<(u8, u8)>> = Some(Some((6, 215)));

#[test]
fn client_e2e_w20b_light_cast_and_cooldown_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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
    let clock = NativeOwnerClock::new(owner);
    let fence = current_fence(owner, session).await?;
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let capabilities = &[4, 6, 7, CAPABILITY_WORLD_LIGHT_V1];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("world light capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    let stored_mana = || {
        sqlx::query_scalar::<_, i32>(
            "SELECT mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).to_vec())
    };
    support::play_selected(owner, admitted, async |mut peer| {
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
        // The unlit join view starts a light publication interval on the frozen owner clock.
        // Advance one interval, which is shorter than Light's cooldown.
        clock.set(owner.owner_now().get() + LIGHT_UPDATE_INTERVAL_MS * 1_000);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while !matches!(own_light(&peer), Some(Some(_))) {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("timed out waiting for the caster light")?;
            peer.wait_for_events(remaining).await?;
        }
        assert_eq!(own_light(&peer), LIGHT_APPEARANCE);
        let after = peer.actor_vitals().ok_or("paid light")?.mana;
        assert_eq!(before - after, 20);
        checkpoint_positions(owner, &mut peer).await?;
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
        assert_eq!(own_light(&peer), LIGHT_APPEARANCE);
        assert_eq!(
            peer.actor_vitals().ok_or("caster after refusal")?.mana,
            after
        );
        checkpoint_positions(owner, &mut peer).await?;
        assert_eq!(
            stored_mana().fetch_one(&h.pool).await?,
            i32::try_from(after)?
        );
        Ok(())
    })
    .await
}
