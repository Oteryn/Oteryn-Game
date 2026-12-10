use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c06_conjures_one_rune_and_refuses_a_second_cast() -> TestResult {
    super::client_case(stringify!(
        client_e2e_c06_conjures_one_rune_and_refuses_a_second_cast
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    blank: NonZeroU32,
    rune: NonZeroU32,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        let before = *client.actor_vitals().ok_or("initial client vitals")?;
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        let minted = |client: &oteryn_session::Session<_>| {
            client.inventory().is_some_and(|inventory| {
                inventory
                    .entries
                    .iter()
                    .any(|item| item.item_definition_ref == rune && item.count.get() == 1)
                    && inventory
                        .entries
                        .iter()
                        .any(|item| item.item_definition_ref == blank && item.count.get() == 1)
            })
        };
        support::wait_for(&mut client, minted).await?;
        let paid = client.actor_vitals().ok_or("paid client vitals")?;
        assert_eq!((paid.mana, paid.soul), (before.mana - 120, before.soul - 2));
        let paid = *paid;
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(client.actor_vitals(), Some(&paid));
        assert!(minted(&client));
        Ok(())
    })
    .await
}
