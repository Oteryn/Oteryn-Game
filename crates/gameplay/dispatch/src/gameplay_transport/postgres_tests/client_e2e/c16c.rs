use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::Target;
use oteryn_session::EntityRef;

#[test]
fn client_e2e_c16c_convince_charges_mana_and_refuses_an_underfunded_cast() -> TestResult {
    let name = stringify!(client_e2e_c16c_convince_charges_mana_and_refuses_an_underfunded_cast);
    super::scenario_with_client(super::Case::ExactMana, name, true)?;
    super::scenario_with_client(super::Case::LowMana, name, true)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    rat: EntityRef,
    committed: bool,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let entry =
            |client: &oteryn_session::Session<_>| client.inventory()?.entries.first().copied();
        let rune = entry(&client).ok_or("Convince Creature rune stack")?;
        let position = client
            .world_entities()
            .and_then(|view| view.get(&rat))
            .ok_or("visible rat")?
            .position;
        let mana = client.actor_vitals().ok_or("initial mana")?.mana;
        assert_eq!(rune.count.get(), 3);
        let feedback = support::use_rune(
            &mut client,
            rune.handle,
            Target::Creature(rat),
            position,
            false,
        )
        .await?;
        if committed {
            assert_eq!(feedback, "Use with: completed");
            support::wait_for(&mut client, |client| {
                entry(client).is_some_and(|item| item.count.get() == 2)
                    && client
                        .actor_vitals()
                        .is_some_and(|vitals| vitals.mana == mana - super::RAT_MANA)
            })
            .await?;
        } else {
            assert_eq!(feedback, "Use with: requirements not met");
            assert_eq!(entry(&client), Some(rune));
            assert_eq!(client.actor_vitals().ok_or("refused cast mana")?.mana, mana);
        }
        Ok(())
    })
    .await
}
