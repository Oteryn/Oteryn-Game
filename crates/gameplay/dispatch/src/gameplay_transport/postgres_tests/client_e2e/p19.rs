use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FreshAdmissionAuthority},
    last_position::AdmissionPosition,
};
use std::time::Duration;

#[test]
fn client_e2e_p19_find_fiend() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::parameter_spell_fixtures::find_fiend_client_scenario(
        async |h, owner, admitted| Some(exercise(h, owner, admitted).await),
    )
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let spell = (1..=owner.spells.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .find(|i| {
            owner
                .spells
                .indexed(*i)
                .is_some_and(|spell| spell.name == "Find Fiend")
        })
        .ok_or("Find Fiend spell")?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 21, 608])
            .ok_or("Find Fiend capabilities")?;
    let actor = admitted.runtime_actor.ok_or("Find Fiend actor")?;
    let session = admitted.game_session_id;
    let fence =
        super::super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    let character = oteryn_protocol_oteryn::CharacterId::decode(fence.character_id.as_bytes())
        .map_err(debug)?;
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();

    support::with_client(owner, admitted, character, async |mut session| {
        let mana = session
            .actor_vitals()
            .ok_or("initial Find Fiend vitals")?
            .mana;
        let invalid = client::spell::parameter_cast(spell, Some("east".into()))
            .ok_or("parameterized Find Fiend")?;
        let refused = client::raw_feature::send(&mut session, &invalid).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        assert_eq!(
            support::spell_feedback(&mut session)?.0,
            "Spells unavailable"
        );
        assert_eq!(
            session
                .actor_vitals()
                .ok_or("unspent Find Fiend mana")?
                .mana,
            mana
        );

        let command = client::spell::parameter_cast(spell, None).ok_or("Find Fiend command")?;
        let accepted = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(accepted.status, client::CommandStatus::Accepted);
        let (message, cue) = support::spell_feedback(&mut session)?;
        assert!(message.starts_with(
            "The monster is below you. Be prepared to find a creature of difficulty level "
        ));
        assert!(matches!(
            cue,
            Some(client::item_effects::PresentationEventKind::MagicEffect { effect_id: 13, .. })
        ));
        let remaining = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let remaining = session
                    .actor_vitals()
                    .ok_or("updated Find Fiend vitals")?
                    .mana;
                if remaining != mana {
                    return Ok::<_, Box<dyn std::error::Error>>(remaining);
                }
                session.wait_for_events(Duration::from_secs(20)).await?;
            }
        })
        .await??;
        assert!(remaining < mana);
        support::logout_position(h, &mut session, (position.x, position.y, position.floor)).await?;
        assert_eq!(
            support::count(h, "SELECT mana::bigint FROM game_character_last_positions").await?,
            i64::from(remaining)
        );
        Ok(())
    })
    .await
}
