//! Seeds and checks shared by the worn ring and the owner copy suites.
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, TestResult};
use crate::gameplay_transport::ComposedFreshAdmission;

pub(super) async fn assert_ring_status(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    invisible: bool,
    full_ms: i64,
) -> TestResult {
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use oteryn_protocol_oteryn::condition_status::{
        CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatus,
    };

    let fence = admitted.item_fence.ok_or("condition status item fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            admitted.runtime_actor.ok_or("condition status actor")?,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_CONDITION_STATUS_V1,
            requires: &[],
        }],
        &[CAPABILITY_CONDITION_STATUS_V1],
    )
    .ok_or("condition-status capability")?;
    let command_id = admitted.continuity.next_command_id;
    let (status, bytes) = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        &mut admitted,
        command_id,
        COMMAND_TYPE_CONDITION_STATUS_QUERY,
        &[],
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    let page = ConditionStatus::decode(&bytes).ok_or("condition status decode")?;
    let effect = page
        .conditions
        .iter()
        .find(|effect| effect.icon == if invisible { 9 } else { 21 })
        .ok_or("the worn ring effect is missing from condition status")?;
    assert!((full_ms - 2_000..=full_ms).contains(&effect.remaining_ms));
    Ok(())
}

/// Seeds a backpack holding two rings of the same definition and a Monk build.
pub(super) async fn seed_custody(
    h: &Harness,
    items: &[(&str, &str); 3],
    food_revision: Option<&str>,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = [70, 90, 94]
        .into_iter()
        .zip(items.iter().copied())
        .chain(food_revision.map(|revision| (96, ("oteryn:item.tibia.i29409", revision))));
    for (seed, (key, revision)) in seeded {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(revision).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (ordinal, seed) in [(1, 90), (2, 94)]
        .into_iter()
        .chain(food_revision.map(|_| (3, 96)))
    {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',10,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,encode($2,'hex')::uuid) ON CONFLICT(character_id) DO UPDATE SET vocation='monk'")
        .bind(id(41).as_slice()).bind(id(30).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
