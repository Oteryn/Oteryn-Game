use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use std::num::NonZeroU32;

#[test]
fn client_e2e_c04_heals_and_shows_cooldown_without_paying_twice() -> TestResult {
    super::client_case(stringify!(
        client_e2e_c04_heals_and_shows_cooldown_without_paying_twice
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    before: ActorVitals,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        let paid = ActorVitals {
            health: before.max_health,
            mana: before.mana - 20,
            ..before
        };
        assert_eq!(client.actor_vitals(), Some(&paid));

        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(client.actor_vitals(), Some(&paid));
        Ok(())
    })
    .await
}
