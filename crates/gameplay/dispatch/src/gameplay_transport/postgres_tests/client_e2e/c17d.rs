use super::super::{TestResult, client_e2e_runtime as support};
use crate::durability::DurabilityRoot;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_session::{EntityRef, PresentationEventKind, PresentationSource, SessionEvent};
use std::num::NonZeroU32;
use std::time::Duration;

// content/presentations/bindings/spell-cues.json binds Challenge's magic_blue effect to id 13.
const CHALLENGE_EFFECT: u32 = 13;

#[test]
fn client_e2e_c17d_challenge_shows_a_cast_and_forces_the_monster_target() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::client_challenge(stringify!(
        client_e2e_c17d_challenge_shows_a_cast_and_forces_the_monster_target
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    rat: ExactActorRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("knight")?;
    support::play_selected(owner, admitted, async |mut client| {
        let target = EntityRef {
            identity: rat.placement_identity(),
            generation: rat.actor_local_generation(),
        };
        let target_position = client
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .ok_or("visible Challenge target")?
            .position;
        let mana = client.actor_vitals().ok_or("before Challenge")?.mana;
        let mut feedback = SpellFeedback::default();
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        assert_eq!(
            client.actor_vitals().ok_or("paid Challenge")?.mana,
            mana - 40
        );
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let events = client.wait_for_events(Duration::from_secs(20)).await?;
                if events.iter().any(|event| {
                    matches!(
                        event,
                        SessionEvent::Presentation(delta) if delta.value.iter().any(|cue| matches!(
                            cue.kind,
                            PresentationEventKind::MagicEffect {
                                effect_id: CHALLENGE_EFFECT,
                                position,
                                source: PresentationSource::Own,
                            } if position == target_position
                        ))
                    )
                }) {
                    return Ok::<_, oteryn_session::SessionError>(());
                }
            }
        })
        .await
        .map_err(|_| "timed out waiting for own Challenge effect")??;
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(
            client.actor_vitals().ok_or("refused Challenge")?.mana,
            mana - 40
        );
        // The wire server and driver share a task. Give this independent AI turn
        // its own holder identity so the server's spell-lane permit cannot forbid
        // the fixture's readiness wait.
        DurabilityRoot::with_holder_owner(
            super::super::srx3_native_source_cast_fixtures::settle_monster_melee_at(
                owner,
                owner.owner_now().get() + 2_000_000,
            ),
        )
        .await?;
        let states = owner.states.spell_states.lock().await;
        let ai = states
            .monster_melee
            .creature_ai
            .state(rat)
            .ok_or("challenged rat AI")?;
        assert_eq!((ai.target(), ai.override_count()), (Some(actor), 1));
        Ok(())
    })
    .await
}
