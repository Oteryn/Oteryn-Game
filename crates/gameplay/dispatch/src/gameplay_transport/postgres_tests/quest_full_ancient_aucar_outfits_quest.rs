//! Prepare Premium, level, arena arrivals and four externally acquired pieces.
//! Earn the base and both addons through production reward and equipment owners.
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::reward_claim_mint::boss_reward::{
    BossRewardCollectRequest, BossRewardCollectionStatus, BossRewardSelection,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority as _, UseCommand},
    equipment_move::move_equipment,
    item_move::{EquipmentMove, EquipmentMoveResult},
    item_ref_admission::NativeItemWeights,
    item_view::ItemKey,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    authored_bindings::Trigger,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{boss_rewards as wire, item_view::EquipmentSlot};
use std::time::Instant;

const NAME: &str = "ancient_aucar_idol_and_broken_iks_equipment";
const QUEST: &str = "oteryn:quest.ancient_aucar_outfits_quest";
const IDOL: u32 = 40578;
const BASE: &str = "oteryn:item-grant.outfit.1597-1598.base";

fn boss_position(creature: &str) -> TestResult<Position> {
    let rooms: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/crystal-lever-candidates.json"
    ))?;
    let room = rooms["records"]
        .as_array()
        .ok_or("lever records")?
        .iter()
        .find(|r| r["creature_key"] == creature)
        .ok_or("boss room")?;
    let [x, y, z]: [u16; 3] = serde_json::from_value(room["boss_position"].clone())?;
    Ok(Position {
        x,
        y,
        floor: -i8::try_from(z)?,
    })
}

#[test]
fn ancient_aucar_idol_and_broken_iks_equipment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::scenario_thread::run_with_stack(NAME, 256 << 20, || {
        quest_npc_scenario(
            boss_position("oteryn:creature.ahau")?,
            Some(250),
            true,
            16,
            |owner, admitted, h| Box::pin(play(owner, admitted, h)),
        )
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    eprintln!("POSTGRES_CASE_STARTED {NAME}");
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let catalogue = owner.quest_catalogue.clone().ok_or("quest catalogue")?;
    let quest = catalogue
        .authored_bindings()
        .and_then(|b| b.quests.iter().find(|q| q.quest == QUEST))
        .ok_or("Ancient Aucar")?;
    let [first, one, two, ahau, mitmah] = quest.stages.as_slice() else {
        return Err("expected five kill bindings".into());
    };
    let (
        Trigger::Kill { counter: route },
        Trigger::Kill {
            counter: first_addon,
        },
        Trigger::Kill {
            counter: second_addon,
        },
        Trigger::Kill {
            counter: finish_ahau,
        },
        Trigger::Kill {
            counter: finish_mitmah,
        },
    ) = (
        &first.trigger,
        &one.trigger,
        &two.trigger,
        &ahau.trigger,
        &mitmah.trigger,
    )
    else {
        return Err("kill counters".into());
    };
    let reward = first_addon
        .outfit_reward
        .as_ref()
        .ok_or("Broken Iks reward")?;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let grants = || {
        sqlx::query_scalar::<_, String>(
            "SELECT unlock_key FROM game_account_appearance_unlock_receipts
             WHERE unlock_key=$1 OR unlock_key LIKE 'oteryn:outfit.ancient_aucar/%'
             ORDER BY unlock_key",
        )
        .bind(BASE)
        .fetch_all(&h.pool)
    };
    assert!(grants().await?.is_empty());
    assert_eq!(carried(h, IDOL).await?, 0);
    super::creature_death_fixtures::death(owner, admitted, &route.creature, 60_000).await?;
    let receipts = || {
        sqlx::query_scalar::<_, String>(
            "SELECT transition_key FROM game_character_quest_receipts
             WHERE transition_key IN ($1,$2,$3,$4,$5) ORDER BY transition_key",
        )
        .bind(&route.key)
        .bind(&first_addon.key)
        .bind(&second_addon.key)
        .bind(&finish_ahau.key)
        .bind(&finish_mitmah.key)
        .fetch_all(&h.pool)
    };
    assert_eq!(receipts().await?, [route.key.as_str()]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT value FROM game_character_quest_tracks WHERE track_key=$1"
        )
        .bind(&route.gate)
        .fetch_one(&h.pool)
        .await?,
        1
    );
    assert!(
        grants().await?.is_empty(),
        "unequipped Ahau must not grant an addon"
    );
    take_idol(owner, admitted, h).await?;
    assert_eq!(carried(h, IDOL).await?, 1);
    owner.refresh_quest_session(session, false).await;
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([4, 6, 11, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &selected,
        )
        .ok_or("item use capabilities")?;
    super::questpc7_outfit_items_fixtures::use_token(owner, admitted, IDOL).await?;
    assert_eq!(carried(h, IDOL).await?, 0);
    assert_eq!(grants().await?, [BASE]);
    eprintln!("POSTGRES_IDOL_CONSUMED {NAME}");

    let position = boss_position(&route.creature)?;
    let slots = [
        EquipmentSlot::Head,
        EquipmentSlot::Armor,
        EquipmentSlot::Legs,
        EquipmentSlot::Feet,
    ];
    assert_eq!(reward.consume_equipped.len(), slots.len());
    let mut equipped = Vec::new();
    for (i, (input, to)) in reward.consume_equipped.iter().zip(slots).enumerate() {
        let n = u64::try_from(i)?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("item fence")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                item: input.item.clone(),
                count: 1,
            },
            100 + n,
            true,
        )
        .await?;
        let item: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT i.item_instance_id FROM game_item_instances i
             JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.definition_production_key=$1 AND i.lifecycle=1",
        )
        .bind(&input.item)
        .fetch_one(&h.pool)
        .await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("equip fence")?;
        let result = move_equipment(
            owner,
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 61_000 + n,
                item_fence: Some(fence.item_fence()),
            },
            EquipmentMove::Equip {
                item: ItemKey::Instance(*item.as_bytes()),
                to,
            },
        )
        .await;
        assert_eq!(result, EquipmentMoveResult::Committed, "{}", input.item);
        equipped.push(item);
    }
    assert_eq!(receipts().await?, [route.key.as_str()]);
    assert_eq!(grants().await?, [BASE]);
    let first_key = reward.outfit.grant_key(1);
    let second_key = second_addon
        .outfit_reward
        .as_ref()
        .ok_or("Vanguard reward")?
        .outfit
        .grant_key(2);
    assert_eq!(first_key, "oteryn:outfit.ancient_aucar/quest-grant/1");
    assert_eq!(second_key, "oteryn:outfit.ancient_aucar/quest-grant/2");
    super::creature_death_fixtures::death(owner, admitted, &first_addon.creature, 62_000).await?;
    assert_eq!(grants().await?, [BASE, first_key.as_str()]);
    assert_eq!(
        receipts().await?,
        [first_addon.key.as_str(), route.key.as_str()]
    );
    let consumed: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT c.item_instance_id FROM game_quest_callback_consumptions c
         JOIN game_item_instances i USING(item_instance_id)
         LEFT JOIN game_character_equipment_slots s USING(item_instance_id)
         WHERE c.transition_key=$1 AND c.quantity=1 AND c.location_kind='equipment'
         AND i.lifecycle=2 AND i.quantity=0 AND s.item_instance_id IS NULL
         ORDER BY c.item_instance_id",
    )
    .bind(&first_addon.key)
    .fetch_all(&h.pool)
    .await?;
    equipped.sort_unstable();
    assert_eq!(consumed, equipped);

    // The authored arena checkpoint stands for the parent City of Gold chapter.
    let mut at = boss_position(&second_addon.creature)?;
    at.x = at.x.checked_sub(1).ok_or("Vanguard approach")?;
    super::qengine_kill_stories_fixtures::move_actor(
        owner,
        actor,
        super::quest_world_callbacks_fixtures::local(at),
    )
    .await?;
    let completion = || {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT completed_character_revision::text FROM game_character_quest_states WHERE quest_key=$1",
        )
        .bind(QUEST)
        .fetch_one(&h.pool)
    };
    assert_eq!(completion().await?, None);
    let mut completed_at = None;
    for command in [62_001, 62_002] {
        super::creature_death_fixtures::death(owner, admitted, &second_addon.creature, command)
            .await?;
        assert_eq!(
            grants().await?,
            [BASE, first_key.as_str(), second_key.as_str()]
        );
        assert_eq!(
            receipts().await?,
            [
                first_addon.key.as_str(),
                second_addon.key.as_str(),
                route.key.as_str(),
                finish_mitmah.key.as_str(),
            ]
        );
        let revision = completion().await?.ok_or("missing s6 completion")?;
        assert_eq!(
            completed_at.get_or_insert_with(|| revision.clone()),
            &revision
        );
    }
    Ok(())
}

async fn take_idol(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let rows: Vec<(sqlx::types::Uuid, i32, i64)> = sqlx::query_as(
        "SELECT death_id,item_ordinal,quantity FROM game_boss_reward_items
         WHERE definition_production_key=$1 AND NOT expired AND collected_transaction_id IS NULL",
    )
    .bind(format!("oteryn:item.tibia.i{IDOL}"))
    .fetch_all(&h.pool)
    .await?;
    let [(id, ordinal, 1)] = rows.as_slice() else {
        return Err(format!("expected one Living Idol, got {rows:?}").into());
    };
    let death = *id.as_bytes();
    let ordinal = u16::try_from(*ordinal)?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("reward content")?;
    let mut intent = wire::COMMAND_TYPE_BOSS_REWARD_TAKE.to_be_bytes().to_vec();
    intent.extend(wire::encode_take_request(&wire::TakeRequest { death, ordinal }).map_err(debug)?);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("reward fence")?
        .item_fence();
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("reward lane")?;
    // Exercise personal chest settlement and a fresh request for the same ordinal.
    for (command, status, moved) in [
        (60_001, BossRewardCollectionStatus::Collected, 1),
        (60_002, BossRewardCollectionStatus::Empty, 0),
    ] {
        let request = BossRewardCollectRequest {
            command: CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            selection: BossRewardSelection::Item { death, ordinal },
            intent: intent.clone(),
            source_placement: "oteryn:reward-chest.instance_custody_fixture".into(),
            content_revision: format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        };
        let result = owner
            .root
            .collect_boss_rewards(
                &permit,
                owner.character,
                owner.holder,
                fence,
                request,
                &NativeItemWeights(native),
                false,
            )
            .await?
            .ok_or("reward collection")?;
        assert_eq!(
            (result.status, result.moved, result.remaining),
            (status, moved, 0)
        );
    }
    Ok(())
}
