use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count_for_item, item_ref, move_for_player, play_selected, runtime,
};
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, connection::AdmittedSession,
    timed_item_clock::ClockCheckpointError,
};
use runtime::equipment::EquipmentSlot::{Head, Ring};
use runtime::inventory::ItemMoveDestination::Equipment;
use std::time::Duration;

use super::super::client_e2e_combat_wait as combat_wait;

#[test]
fn client_e2e_i15_worn_energy_ring_spends_two_mana_per_damage_and_refuses_wrong_slot() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::I15)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let key = "oteryn:item.tibia.i3051";
    // The equipment writer checks the durable vocation when admitting the ring.
    support::seed_build(h, "knight", 0).await?;
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, key, 1, 0)]).await?;
    let ring = item_ref(owner, key)?;
    let active = item_ref(owner, "oteryn:item.tibia.i3088")?;
    let actor = admitted.runtime_actor.ok_or("player actor")?;
    let session = admitted.game_session_id;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("player vitals")?
            .restore_saved_vitals(100, 40);
    }
    play_selected(owner, admitted, async |mut client| {
        let item = carried_handle(&client, ring)?;
        assert_eq!(move_for_player(&mut client, item, Equipment(Head)).await?, "This item does not fit this slot");
        assert_eq!(carried_handle(&client, ring)?, item);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 0);

        assert_eq!(move_for_player(&mut client, item, Equipment(Ring)).await?, "Item moved");
        combat_wait::for_client_state(&mut client, "worn Energy Ring", |client| {
            client.inventory().is_some_and(|inventory| inventory.equipment.iter().any(|entry| entry.slot == Ring && entry.item.item_definition_ref == active))
        }).await?;
        let initial = *client.actor_vitals().ok_or("HUD vitals before shield hit")?;
        assert!(initial.mana >= 10);
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                owner.owner_now().get(),
            );
            states.apply_creature_damage_native(&runtime, actor, session, 5, now).ok_or("combat owner hit")?;
        }
        combat_wait::for_client_state(&mut client, "mana shield debit", |client| {
            client.actor_vitals().is_some_and(|vitals| vitals.mana != initial.mana)
        }).await?;
        let visible = client.actor_vitals().ok_or("HUD vitals with shield")?;
        assert_eq!((visible.health, visible.mana), (initial.health, initial.mana - 10));
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.item_instance_id=encode($1,'hex')::uuid AND s.slot=8 AND i.definition_production_key='oteryn:item.tibia.i3051'", 90).await?, 1);

        // The equipped view projects the active form. The timed row first appears on a
        // checkpoint that debits a nonzero interval from the base item's owner clock.
        let equipped_at = owner.states.timed_items.sessions.lock().await
            .get(&session)
            .and_then(|clock| clock.items.get(&id(90)))
            .ok_or("worn Energy Ring clock")?
            .at_ms;
        let first_debit = owner.clock_origin + Duration::from_millis(equipped_at + 1);
        tokio::time::sleep_until(tokio::time::Instant::from_std(first_debit)).await;
        AdmissionRetryBudget::for_root(&session, owner.root)
            .retry_command_guard(async || {
                let _lane = owner.spell_lane_permit().await?;
                match ClockCheckpointError::classify(owner.checkpoint_equipment_clock(actor, session, true).await) {
                    CheckoutOutcome::Acquired(()) => Ok(Ok(())),
                    CheckoutOutcome::Busy(busy) => Err(DurabilityError::HolderBusy(busy)),
                    CheckoutOutcome::Failed(error) => Ok(Err(error)),
                }
            })
            .await?
            .map_err(debug)?;
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid AND remaining_ms>0", 90).await?, 1);
        Ok(())
    }).await
}
