use super::super::{TestResult, client_e2e_runtime as support};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    combat::{CombatCommand, EntityRef, run_combat},
    spell::{SpellFeedback, cast_selected},
};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c18a_scorch_aims_from_the_held_target_and_refuses_without_it() -> TestResult {
    super::run_case(
        stringify!(client_e2e_c18a_scorch_aims_from_the_held_target_and_refuses_without_it),
        super::Case::ClientAim,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    held: EntityRef,
    east: ExactActorRef,
    north: ExactActorRef,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let visible = |client: &oteryn_session::Session<_>, actor: ExactActorRef| {
            client.world_entities().is_some_and(|view| {
                view.iter()
                    .any(|entity| entity.entity.identity == actor.placement_identity())
            })
        };
        assert!(visible(&client, east));
        assert!(visible(&client, north));
        let mut feedback = SpellFeedback::default();
        let mana = client.actor_vitals().ok_or("Scorch mana")?.mana;
        cast_selected(&mut client, &mut feedback, spell, true).await?;
        assert_eq!(feedback.text(), Some("Select a target first"));
        assert_eq!(
            client.actor_vitals().ok_or("refused Scorch mana")?.mana,
            mana
        );
        assert!(visible(&client, east));

        support::target(&mut client, held).await?;
        let cast = run_combat(&mut client, &mut feedback, CombatCommand::Cast(spell)).await?;
        assert_eq!(cast.text(), Some("Spell cast"));
        assert_eq!(
            client.actor_vitals().ok_or("paid Scorch mana")?.mana,
            mana - 8
        );
        support::wait_for(&mut client, |client| !visible(client, east)).await?;
        assert!(visible(&client, north));
        assert!(
            client
                .world_entities()
                .and_then(|view| view.get(&held))
                .is_some()
        );
        Ok(())
    })
    .await
}
