use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_session::EntityKind;
use std::num::NonZeroU32;

#[test]
fn client_e2e_c13_familiar_cast_and_level_refusal_are_visible() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::scenario(admin.clone(), super::Case::ClientFamiliar).await?;
        super::scenario(admin, super::Case::ClientLowLevel).await
    })
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    expected: bool,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        let before = *client
            .actor_vitals()
            .ok_or("initial familiar cast vitals")?;
        let creatures = |client: &oteryn_session::Session<_>| {
            client.world_entities().map(|view| {
                view.iter()
                    .filter(|entity| entity.kind == EntityKind::Creature)
                    .count()
            })
        };
        let count = creatures(&client).ok_or("initial visible entities")?;
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        if expected {
            assert_eq!(feedback.text(), Some("Spell cast"));
            assert_eq!(
                client.actor_vitals().ok_or("paid familiar vitals")?.mana,
                before.mana - 3_000
            );
            support::wait_for(&mut client, |client| creatures(client) == Some(count + 1)).await?;
        } else {
            assert_eq!(feedback.text(), Some("Spells unavailable"));
            assert_eq!(client.actor_vitals(), Some(&before));
            assert_eq!(creatures(&client), Some(count));
        }
        Ok(())
    })
    .await
}
