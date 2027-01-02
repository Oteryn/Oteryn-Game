use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::{native_journal_description_and_resume, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step};
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::item_loop_move::QuickLootInput;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quick_loot::{
    QuickLootAction, QuickLootRequest, decode_quick_loot_result,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(super) const NAME: &str = "annual-vintage-native";
const EMILIE: &str = "oteryn:npc.emilie";
const GRUFFY: &str = "oteryn:npc.gruffy";
const BERRY: &str = "oteryn:item.tibia.i12252";
const WOLF: &str = "oteryn:creature.winter_wolf";
const STARTED: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/s1";
const COLLECTED: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/collected";
const BATCH: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/batch";
const SETTLED_AT: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/settled-at";

pub(super) const START: Position = Position {
    x: 32357,
    y: 32183,
    floor: -7,
};
const CELLAR: Position = Position {
    x: 32568,
    y: 31583,
    floor: -8,
};
const HUNT: Position = Position {
    x: 31980,
    y: 31678,
    floor: -7,
};
const MOULD: Position = Position {
    x: 32573,
    y: 31563,
    floor: -8,
};
const MOULD_APPROACH: Position = Position { x: 32572, ..MOULD };
const VAT_APPROACH: Position = Position {
    x: 32574,
    y: 31569,
    floor: -8,
};

const SUGAR: Position = Position {
    x: 32596,
    ..VAT_APPROACH
};
const SUGAR_APPROACH: Position = Position {
    x: SUGAR.x - 1,
    ..SUGAR
};
const FOUNTAIN: Position = Position {
    x: 32565,
    y: 31574,
    floor: -8,
};
const FOUNTAIN_APPROACH: Position = Position {
    x: FOUNTAIN.x + 1,
    ..FOUNTAIN
};

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[
            CELLAR,
            HUNT,
            MOULD,
            MOULD_APPROACH,
            VAT_APPROACH,
            SUGAR,
            SUGAR_APPROACH,
            FOUNTAIN,
            FOUNTAIN_APPROACH,
        ],
    )
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn pick_berry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    creature: &str,
    command: u64,
    busy_season_lookup: bool,
) -> TestResult {
    use crate::gameplay_transport::kill_reward::{DrainOutcome, VINTAGE_LOOT_BUSY};
    if busy_season_lookup {
        let target =
            super::qengine_kill_stories_fixtures::queue_death(owner, &admitted, creature, command)
                .await?;
        let result = VINTAGE_LOOT_BUSY
            .scope(
                (),
                Box::pin(owner.drain_kill_rewards(admitted.game_session_id)),
            )
            .await;
        assert_eq!(
            result,
            DrainOutcome::Deferred,
            "the busy season read defers the loot roll"
        );
        super::qengine_kill_stories_fixtures::drain_deaths(owner, &admitted, &[target]).await?;
    } else {
        super::qengine_kill_stories_fixtures::death(owner, &admitted, creature, command).await?;
    }
    let found: Option<(sqlx::types::Uuid, sqlx::types::Uuid)> = sqlx::query_as(
        "SELECT item_instance_id, parent_item_instance_id
         FROM game_item_corpse_container_entries
         JOIN game_item_instances USING(item_instance_id)
         WHERE definition_production_key=$1 AND quantity=1 AND lifecycle=1",
    )
    .bind(BERRY)
    .fetch_optional(&h.pool)
    .await?;
    let (berry, corpse) =
        found.ok_or_else(|| format!("the qualified {creature} must drop a winterberry bunch"))?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("vintage item fence")?;
    let (status, reply) = owner
        .execute_quick_loot(
            admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command + 1,
                item_fence: Some(fence.item_fence()),
            },
            QuickLootInput::Legacy(QuickLootRequest {
                action: QuickLootAction::Click,
                corpse: Some(*corpse.as_bytes()),
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }),
        )
        .await
        .ok_or("vintage Quick Loot response")?;
    assert_eq!(status, CommandStatus::Accepted);
    let outcome = decode_quick_loot_result(&reply).map_err(debug)?;
    assert!(
        outcome
            .items
            .iter()
            .any(|item| item.item == *berry.as_bytes() && item.accepted)
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("vintage native content")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let berry = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", BERRY, "definition-r1"))
        .ok_or("winterberry definition")?;

    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let placements = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [emilie, gruffy] =
        install_published(owner, admitted, [EMILIE, GRUFFY], &placements).await?;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    let required = [
        oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ];
    capabilities.extend(required);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("vintage capabilities")?;
    for capability in required {
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        );
    }

    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, admitted).await?,
        START
    );
    assert!(
        owner
            .states
            .chat
            .npc_talk()
            .is_some_and(|book| book.get(EMILIE).is_some())
    );
    talk(owner, admitted, emilie, 200, "hi").await?;
    talk(owner, admitted, emilie, 201, "cellar assignment").await?;
    assert_eq!(stage(h, STARTED).await?, Some(1));
    talk(owner, admitted, emilie, 202, "cellar").await?;
    let refused = talk(owner, admitted, emilie, 203, "yes").await?;
    assert_eq!(
        refused,
        ["You need at least three bunches of winterberries to enter."]
    );
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, admitted).await?,
        START
    );

    arrive(owner, admitted, tile(HUNT)).await?;
    let hunters = [
        "oteryn:creature.blue_djinn",
        "oteryn:creature.dragon_hatchling",
        "oteryn:creature.renegade_quara_constrictor",
        "oteryn:creature.renegade_quara_mantassin",
    ];
    for total in 1..=10 {
        let creature = hunters
            .get(usize::try_from(total - 1)?)
            .copied()
            .unwrap_or(WOLF);
        pick_berry(
            owner,
            *admitted,
            h,
            creature,
            300 + u64::try_from(total)? * 2,
            total == 1,
        )
        .await?;
        assert_eq!(stage(h, COLLECTED).await?, Some(total));
        assert_eq!(carried(h, 12252).await?, total);
    }
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    super::qengine_kill_stories_fixtures::death(owner, admitted, hunters[0], 330).await?;
    assert_eq!(stage(h, COLLECTED).await?, Some(10));
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_corpse_container_entries JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1 AND lifecycle=1").bind(BERRY).fetch_one(&h.pool).await?,0);
    arrive(owner, admitted, tile(START)).await?;
    talk(owner, admitted, emilie, 400, "hi").await?;
    talk(owner, admitted, emilie, 401, "cellar").await?;
    talk(owner, admitted, emilie, 402, "yes").await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, admitted).await?,
        CELLAR
    );
    assert_eq!(carried(h, 12252).await?, 10);

    arrive(owner, admitted, tile(VAT_APPROACH)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_ne!(stage(h, BATCH).await?, Some(11));
    arrive(owner, admitted, tile(MOULD_APPROACH)).await?;
    for total in 1..=10 {
        let mould = object_target(owner, tile(MOULD), 1)?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(berry),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(mould)),
            use_with_position: None,
        })
        .map_err(debug)?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("vintage world action clock")?;
        let command = admitted.continuity.next_command_id;
        let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(stage(h, BATCH).await?, Some(total));
        assert_eq!(carried(h, 12252).await?, 10 - total);
    }
    arrive(owner, admitted, tile(VAT_APPROACH)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_eq!(stage(h, BATCH).await?, Some(11));

    arrive(owner, admitted, tile(CELLAR)).await?;
    talk(owner, admitted, gruffy, 500, "hi").await?;
    assert_eq!(
        talk(owner, admitted, gruffy, 501, "vintage").await?,
        ["The vintage is complete. Here are your potions."],
    );
    assert_eq!(stage(h, BATCH).await?, Some(12));
    let settled_at = stage(h, SETTLED_AT).await?.ok_or("settled vintage clock")?;
    assert!(settled_at <= h.root.read_quest_clock().await?);
    // The settled batch has no answer left; a new one still waits for the next day.
    for (command, text) in [(502, "vintage"), (503, "next vintage")] {
        let lines = talk_expecting(
            owner,
            admitted,
            gruffy,
            command,
            text,
            NpcIntentDisposition::Rejected,
        )
        .await?;
        assert!(lines.is_empty(), "{text}: {lines:?}");
    }
    assert_eq!(stage(h, BATCH).await?, Some(12));
    assert_eq!(carried(h, 266).await?, 3);
    assert_eq!(carried(h, 268).await?, 3);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Annual Autumn Vintage",
        "The winterberry vintage",
        true,
    )
    .await?;
    assert!(journal.contains("Gruffy"), "{journal}");

    // Restore a prior-day timestamp after asserting the actual same-day payout.
    // The callback writer and its SQL receipt verifier both use the real transaction clock.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(SETTLED_AT.into(), settled_at - 86_400)],
        168,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert_eq!(
        talk(owner, admitted, gruffy, 504, "next vintage").await?,
        ["Gather ten bunches for today's vintage."]
    );
    assert_eq!(stage(h, BATCH).await?, Some(0));
    assert_eq!(stage(h, COLLECTED).await?, Some(0));
    talk(owner, admitted, gruffy, 505, "Thais").await?;
    talk(owner, admitted, gruffy, 506, "yes").await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, admitted).await?,
        START
    );
    // The second daily hunt provides physical berries for the separate World batch.
    arrive(owner, admitted, tile(HUNT)).await?;
    for command in [600, 602, 604] {
        pick_berry(owner, *admitted, h, WOLF, command, false).await?;
    }
    arrive(owner, admitted, tile(START)).await?;
    let world = owner.world_id;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'vintage-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-10-01 10:00 Europe/Berlin','2026-10')")
        .bind(world.as_bytes().as_slice()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    owner.reset_epoch = 1;
    talk(owner, admitted, emilie, 610, "hi").await?;
    let enrolled = talk(owner, admitted, emilie, 611, "join vintage").await?;
    assert_eq!(
        stage(h, oteryn_gameplay_quests::quest::autumn_vintage::PROGRESS).await?,
        Some(1),
        "{enrolled:?}"
    );
    let denied = talk(owner, admitted, emilie, 612, "join vintage").await?;
    assert_ne!(enrolled, denied);
    assert_eq!(carried(h, 12252).await?, 3);
    // Historical deposits in two October windows of the same year count once.
    let prior = |cycle: i32| async move {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_world_production_actions(world_id,event_key,cycle,character_id,game_session_id,command_id,transition_key,reset_epoch,batch,action)
         SELECT world_id,event_key,$1,character_id,game_session_id,$1,'oteryn:quest-transition/autumn-vintage/deposit',reset_epoch,0,'deposit'
         FROM game_world_production_actions WHERE action='join' LIMIT 1").bind(cycle).execute(&mut *tx).await?;
        tx.commit().await
    };
    prior(20241).await?;
    prior(20242).await?;
    let awards = || async {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key='oteryn:achievement/berry_picker'").fetch_one(&h.pool).await
    };
    arrive(owner, admitted, tile(MOULD_APPROACH)).await?;
    // The rest of the World already contributed 97 berries to this load.
    sqlx::query("UPDATE game_world_production SET state=jsonb_set(state,'{batch,berries}','97') WHERE cycle=20261 AND event_key='autumn_vintage'").execute(&h.pool).await?;
    for remaining in (0..3).rev() {
        if remaining == 1 {
            prior(20221).await?;
        }
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(berry),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(owner, tile(MOULD), 1)?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("mould clock")?;
        let command = admitted.continuity.next_command_id;
        let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        assert_eq!(carried(h, 12252).await?, remaining);
        assert_eq!(
            stage(h, oteryn_gameplay_quests::quest::autumn_vintage::PROGRESS).await?,
            Some(2)
        );
        assert_eq!(awards().await?, i64::from(remaining < 2));
    }
    let vat = Position {
        y: 31570,
        ..VAT_APPROACH
    };
    let bucket = "oteryn:item.tibia.i2873";
    let sugar_item = "oteryn:item.tibia.i12275";
    let state = || async {
        sqlx::query_scalar::<_,sqlx::types::Json<crate::durability::world_event::production::Production>>(
        "SELECT state FROM game_world_production WHERE cycle=20261 AND event_key='autumn_vintage'"
    ).fetch_one(&h.pool).await
    };
    use crate::durability::world_event::production::{Phase, Supply};
    assert_eq!(state().await?.0.batch.phase, Phase::Treading);
    arrive(owner, admitted, tile(VAT_APPROACH)).await?;
    for direction in [StepDirection::South, StepDirection::North] {
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
    }
    assert_eq!(
        state().await?.0.batch.phase,
        Phase::Interrupted(Supply::Sugar)
    );
    arrive(owner, admitted, tile(SUGAR_APPROACH)).await?;
    for first in [true, false] {
        let pile = object_target(owner, tile(SUGAR), 1)?;
        let command = admitted.continuity.next_command_id;
        let result = super::questpc8_authored_programmes_fixtures::use_target(
            owner, admitted, command, &pile,
        )
        .await?;
        assert_eq!(result == UseDisposition::Committed, first);
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        assert_eq!(carried(h, 12275).await?, 1);
    }
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("bucket fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: SUGAR_APPROACH,
            item: bucket.into(),
            count: 1,
        },
        44,
        true,
    )
    .await?;
    arrive(owner, admitted, tile(FOUNTAIN_APPROACH)).await?;
    assert_eq!(
        use_supply(owner, admitted, bucket, FOUNTAIN, 1).await?,
        UseDisposition::Committed
    );
    arrive(owner, admitted, tile(VAT_APPROACH)).await?;
    let water = || async {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_fluid_states f JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i2873' AND f.fluid_subtype=1").fetch_one(&h.pool).await
    };
    assert_ne!(
        use_supply(owner, admitted, bucket, vat, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(water().await?, 1);
    assert_eq!(
        use_supply(owner, admitted, sugar_item, vat, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 12275).await?, 0);
    assert_eq!(state().await?.0.batch.phase, Phase::Treading);
    for direction in [StepDirection::South, StepDirection::North] {
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
    }
    assert_eq!(
        state().await?.0.batch.phase,
        Phase::Interrupted(Supply::Water)
    );
    assert_eq!(
        use_supply(owner, admitted, bucket, vat, 0).await?,
        UseDisposition::Committed
    );
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert_ne!(
        use_supply(owner, admitted, bucket, vat, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(state().await?.0.batch.phase, Phase::Treading);
    assert_eq!(carried(h, 2873).await?, 1);
    assert_eq!(water().await?, 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_world_production_actions WHERE action IN ('sugar','water')"
        )
        .fetch_one(&h.pool)
        .await?,
        2
    );
    // A live swarm blocks treading until the last individual is cleared.
    let mut pests = Vec::new();
    {
        let mut runtime = owner.runtime.lock().await;
        let species = "oteryn:creature.berrypest";
        let hp = runtime
            .companion_policy(species)
            .map_err(debug)?
            .maximum_health;
        for x in [32578, 32579] {
            let pest = runtime
                .admit_encounter_actor(
                    species,
                    hp,
                    crate::foundation::MovementLocalPosition {
                        x,
                        y: 31570,
                        floor: 8,
                    },
                )
                .map_err(debug)?;
            runtime
                .install_creature_policy(pest, species)
                .map_err(debug)?;
            pests.push(pest);
        }
    }
    for direction in [StepDirection::South, StepDirection::North] {
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
        assert_eq!(state().await?.0.batch.treads, 4);
        owner
            .runtime
            .lock()
            .await
            .remove_encounter_actor(pests.pop().ok_or("missing pest")?)
            .map_err(debug)?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
    }
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_eq!(state().await?.0.batch.treads, 5);
    Ok(())
}

async fn use_supply(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    at: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("supply clock")?;
    let definition = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
        .ok_or("vat supply")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(object_target(
            owner,
            tile(at),
            ordinal,
        )?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, result, _) = super::rust_lottery_fixtures::exchange_latest_source(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(definition),
    )
    .await?;
    *admitted = next;
    Ok(result)
}
