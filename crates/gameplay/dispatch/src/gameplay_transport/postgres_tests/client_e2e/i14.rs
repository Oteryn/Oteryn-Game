use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count, count_for_item, item_ref, use_carried, wait_inventory,
    with_step_peer,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use std::sync::atomic::Ordering;

#[test]
fn client_e2e_i14_health_potion_heals_and_refuses_during_exhaustion() -> TestResult {
    support::scenario(Case::I14)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let key = "oteryn:item.tibia.i266";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, key, 3, 0)]).await?;
    let potion = item_ref(owner, key)?;
    let flask = item_ref(owner, "oteryn:item.tibia.i285")?;
    let actor = admitted.runtime_actor.ok_or("player actor")?;
    let session = admitted.game_session_id;
    {
        let runtime = owner.runtime.lock().await;
        let mut players = owner.states.spell_states.lock().await;
        players
            .get_mut(&runtime, actor, session)
            .ok_or("player spell state")?
            .restore_saved_vitals(10, 0);
    }
    with_step_peer(owner, admitted, async |mut client| {
        let before = *client.actor_vitals().ok_or("initial HUD vitals")?;
        assert_eq!(before.health, 10);
        owner.states.test_owner_time.store(owner.owner_now().get() + 1, Ordering::Relaxed);
        let item = carried_handle(&client, potion)?;
        assert_eq!(use_carried(&mut client, item).await?, "Use: completed");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|item| item.item_definition_ref == flask)).await?;
        support::wait_vitals(&mut client, |vitals| vitals.health > before.health).await?;
        let healed = *client.actor_vitals().ok_or("healed HUD vitals")?;
        assert!((135.min(before.max_health)..=185.min(before.max_health)).contains(&healed.health));
        let after = client.inventory().ok_or("backpack after potion")?.clone();
        let potion_handle = carried_handle(&client, potion)?;
        assert_eq!(use_carried(&mut client, potion_handle).await?, "Use: exhausted");
        assert_eq!(client.actor_vitals(), Some(&healed));
        assert_eq!(client.inventory(), Some(&after));
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1", 90).await?, 2);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_use_records WHERE source_definition_production_key='oteryn:item.tibia.i266'").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i285' AND i.lifecycle=1").await?, 1);
        Ok(())
    }).await
}
