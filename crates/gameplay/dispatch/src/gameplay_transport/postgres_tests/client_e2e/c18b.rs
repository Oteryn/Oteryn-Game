use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    combat::{CombatCommand, EntityRef, SpellTargetPosition, run_combat},
    spell::SpellFeedback,
};
use std::num::NonZeroU32;
use std::time::Duration;

#[test]
fn client_e2e_c18b_divine_barrage_uses_the_clicked_tile_after_target_selection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::scenario(super::PALADIN, super::Targeting::Client)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED client_e2e_c18b_divine_barrage_uses_the_clicked_tile_after_target_selection"
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    target: EntityRef,
    position: SpellTargetPosition,
    cost: u32,
) -> TestResult {
    support::play_selected(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        let mana = client.actor_vitals().ok_or("initial barrage mana")?.mana;
        let intent = CombatCommand::CastAt { spell, position };
        let refusal = run_combat(&mut client, &mut feedback, intent).await?;
        assert_eq!(refusal.text(), Some("Select a target first"));
        assert_eq!(
            client.actor_vitals().ok_or("refused barrage mana")?.mana,
            mana
        );
        support::target(&mut client, target).await?;
        let hit = run_combat(&mut client, &mut feedback, intent).await?;
        assert_eq!(hit.text(), Some("Spell cast"));
        assert_eq!(
            client.actor_vitals().ok_or("paid barrage mana")?.mana,
            mana - cost
        );
        tokio::time::timeout(Duration::from_secs(20), async {
            while !client
                .world_entities()
                .is_some_and(|view| view.get(&target).is_none())
            {
                client
                    .service_liveness_discarding_events(Duration::from_millis(20))
                    .await?;
            }
            Ok::<_, oteryn_session::SessionError>(())
        })
        .await
        .map_err(|_| "timed out waiting for the clicked Barrage target to disappear")??;
        Ok(())
    })
    .await
}
