use super::super::{TestResult, client_e2e_runtime as support};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_session::{PresentationEventKind, PresentationSource, SessionEvent};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c17d_challenge_shows_a_cast_and_forces_the_monster_target() -> TestResult {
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
    support::play(owner, admitted, async |mut client| {
        let mana = client.actor_vitals().ok_or("before Challenge")?.mana;
        let mut feedback = SpellFeedback::default();
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        assert_eq!(
            client.actor_vitals().ok_or("paid Challenge")?.mana,
            mana - 40
        );
        assert!(client.take_events().iter().any(|event| matches!(
            event,
            SessionEvent::Presentation(delta) if delta.value.iter().any(|cue| matches!(
                cue.kind, PresentationEventKind::MagicEffect { source: PresentationSource::Own, .. }
            ))
        )));
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(
            client.actor_vitals().ok_or("refused Challenge")?.mana,
            mana - 40
        );
        let clock = super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
        clock.set(owner.owner_now().get() + 2_000_000);
        owner.drain_monster_melee().await;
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
