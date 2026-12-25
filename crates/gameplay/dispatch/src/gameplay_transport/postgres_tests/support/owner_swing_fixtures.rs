//! The attacker, the weapons and the swings that the scenarios of the owner copies share.
use super::full_world_support::*;
use super::memory_cast_fixtures::{Owner, prove};
use crate::durability::character_equipment::EquippedItem;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::observe_passes;

pub(super) const SWORD: &str = "oteryn:item.tibia.i3264";
const BOW: &str = "oteryn:item.tibia.i3350";
const QUIVER: &str = "oteryn:item.tibia.i35562";
const ARROW: &str = "oteryn:item.tibia.i3447";
const WAND: &str = "oteryn:item.tibia.i25760";

#[derive(Clone, Copy)]
pub(super) enum Case {
    Melee,
    Quiver,
    Crowded,
    Wand,
}

#[derive(Clone, Copy)]
pub(super) struct Fight {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) rat: ExactActorRef,
    pub(super) fence: CurrentCharacterItemFence,
}

/// Test-only custody: the sword in the backpack, or the ranged weapon worn.
pub(super) async fn seed_items(h: &Harness, case: Case) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let items: &[(u8, &str, u32)] = match case {
        Case::Melee => &[(90, SWORD, 1)],
        // Two stacks of the same arrow: a shot is paid from the higher ordinal, which is 74.
        Case::Quiver => &[
            (70, BOW, 1),
            (72, QUIVER, 1),
            (74, ARROW, 100),
            (75, ARROW, 7),
        ],
        Case::Crowded => &[(70, BOW, 1), (72, QUIVER, 1), (74, ARROW, 100)],
        Case::Wand => &[(70, WAND, 1)],
    };
    for &(seed, key, quantity) in items {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                seed,
                key,
                "definition-r1",
                quantity,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        let placed = match (seed, case) {
            (90, _) => {
                sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id) SELECT character_id,world_id,item_instance_id,encode($2,'hex')::uuid,20,encode($2,'hex')::uuid FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(41).as_slice()).bind(id(seed).as_slice()).execute(&mut *tx).await?
            }
            (74 | 75, _) => {
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
                    .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).bind(if seed == 74 { 2_i64 } else { 1_i64 }).execute(&mut *tx).await?
            }
            (_, case) => {
                let slot = if seed == 70 && matches!(case, Case::Quiver | Case::Crowded) { 5_i16 } else { 6 };
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                    .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(seed).as_slice()).execute(&mut *tx).await?
            }
        };
        assert_eq!(placed.rows_affected(), 1);
    }
    tx.commit().await?;
    Ok(())
}

/// One swing three seconds after the last one, with full vitals: the root passes of the weapon
/// refresh and of the swing itself.
pub(super) async fn swing(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult<(u64, u64)> {
    owner.clock_origin -= Duration::from_secs(3);
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, fight.actor, fight.session)
            .ok_or("live player")?
            .restore_saved_vitals(u32::MAX, u32::MAX);
    }
    let ((), read) = observe_passes(owner.refresh_attack_weapon(fight.actor, fight.session)).await;
    let now = owner.owner_now();
    let ((), swung) = observe_passes(owner.drain_auto_attacks_at(now)).await;
    Ok((read, swung))
}

pub(super) async fn health(owner: &Owner<'_, '_, '_>, fight: Fight) -> TestResult<u64> {
    owner
        .runtime
        .lock()
        .await
        .live_creature_health(fight.rat)
        .ok_or_else(|| "live rat".into())
}

/// Without a proof every swing reads; the first proven swing fills the copies.
pub(super) async fn cold(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let (read, swung) = swing(owner, fight).await?;
    assert!(read + swung > 0, "an unproven swing reads");
    assert!(owner.states.owner_copies.swing(fight.session).is_none());
    prove(owner).await?;
    // The first sight of the session comes before its copies are read, or it drops them.
    let _ = owner.states.owner_copies.note(fight.session);
    prove(owner).await?;
    let (read, _) = swing(owner, fight).await?;
    assert!(read > 0, "the first proven swing fills the copies");
    let copy = owner
        .states
        .owner_copies
        .swing(fight.session)
        .ok_or("swing copies")?;
    assert!(copy.talisman.is_some());
    assert_eq!(copy.proficiency, owner.proficiency_catalogue.is_some());
    Ok(())
}

pub(super) async fn stored_arrows(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(74).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The stored count and revision of the second stack of the same arrow.
pub(super) async fn second_stack(h: &Harness) -> TestResult<(i64, String)> {
    Ok(sqlx::query_as(
        "SELECT quantity,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(75).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The arrows of the first stack in the quiver copy, absent while no usable copy is held.
pub(super) fn copied_arrows(owner: &Owner<'_, '_, '_>, session: GameSessionId) -> Option<i64> {
    let copy = owner.states.owner_copies.swing(session)?;
    let quiver: &[EquippedItem] = &copy.quiver;
    quiver
        .iter()
        .find(|item| item.item_instance_id == id(74))
        .map(|item| i64::from(item.quantity))
}
