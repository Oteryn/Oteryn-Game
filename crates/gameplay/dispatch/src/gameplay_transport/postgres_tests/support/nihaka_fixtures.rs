use super::classic_quests_fixtures::{install_published, travel};
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{
    input_item, local, native_journal_description_and_resume, wire, wire_commands,
};
use super::questpc8_authored_programmes_fixtures::step;
use super::shards_research_fixtures::{
    enable_native_views, interact_from, quantity, speak_quest_wire,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) const VARIANT: &str = "nihaka";
const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const TRACK: &str = "oteryn:quest-progress/authored/within-the-tides/";
const DAMSELFLY: &str = "oteryn:creature.emerald_damselfly";
const KUSUMA: &str = "oteryn:creature.kusuma";
const VENERABLE: &str = "oteryn:creature.venerable_foam_stalker";
const VENERABLE_SOURCE: &str = "oteryn:spawn.marapur_wedding.x33762_y32776_z9";
const REEF: Position = at(33762, 32776, 9);
const REEF_APPROACH: Position = at(33763, 32776, 9);
const BASIN: Position = at(33703, 32804, 5);
const BASIN_APPROACH: Position = at(33705, 32803, 5);
const FLOWER: Position = at(33738, 32680, 5);
const FLOWER_APPROACH: Position = at(33738, 32681, 5);
pub(super) const START: Position = at(33720, 32769, 3);
const VRISAKI: Position = at(33779, 32733, 2);
const KUSUMA_ENTRY: Position = at(33711, 32771, 5);
const KUSUMA_APPROACH: Position = at(33712, 32771, 5);
const KUSUMA_LANDING: Position = at(33710, 32777, 5);
const KUSUMA_CHEST: Position = at(33712, 32777, 5);
const KUSUMA_CHEST_APPROACH: Position = at(33711, 32777, 5);
const BUTTERFLY_KIT: u32 = 4863;
const CAPTURED_DAMSELFLY: u32 = 39340;
const CORAL_FLOWER: u32 = 39141;
const SPUME: u32 = 39240;

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position {
        x,
        y,
        floor: -floor,
    }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[VRISAKI, BASIN, FLOWER, KUSUMA_ENTRY, KUSUMA_CHEST, REEF],
    )
}

async fn speak(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    phrases: &[&str],
) -> TestResult {
    speak_quest_wire(owner, admitted, npc, phrases).await
}

pub(super) async fn track(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
    )
    .bind(format!("{TRACK}{track}"))
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn prerequisites(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    active: &[(&str, i64)],
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides definition")?;
    let active = active
        .iter()
        .map(|(key, val)| (format!("{TRACK}{key}"), *val))
        .collect::<Vec<_>>();
    seed_quest_prerequisites(h, owner, admitted, &active, 87).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

pub(super) async fn carried_prerequisites(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    appearances: &[u32],
) -> TestResult {
    for (index, appearance) in appearances.iter().enumerate() {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest prerequisite fence")?
            .ok_or("quest prerequisite fence")?;
        let offering = oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position,
            item: format!("oteryn:item.tibia.i{appearance}"),
            count: 1,
        };
        input_item(
            owner,
            fence.item_fence(),
            &offering,
            280 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    Ok(())
}

async fn use_kit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: EntityRef,
) -> TestResult<UseDisposition> {
    let tool = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i4863", "definition-r1"))
        .ok_or("Butterfly Conservation Kit")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(tool),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    decode_use_result(&reply).map_err(debug)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prerequisites(
        h,
        owner,
        admitted,
        &[
            ("story", 7),
            ("lovers-intro", 1),
            ("observatory", 8),
            ("lovers-candra-omens", 2),
        ],
    )
    .await?;
    // The carried bait has its own native recipe case.
    carried_prerequisites(owner, admitted, START, &[39339]).await?;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let mut world = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?;
    world
        .spawns
        .sources
        .retain(|source| source.key == VENERABLE_SOURCE);
    assert_eq!(world.spawns.point_count(), 1);
    let npcs = world.npcs;
    let [nihaka, vrisaki] = install_published(
        owner,
        admitted,
        ["oteryn:npc.nihaka", "oteryn:npc.vrisaki"],
        &npcs,
    )
    .await?;
    travel(owner, admitted, VRISAKI).await?;
    speak(owner, admitted, vrisaki, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-nihaka-omens").await?, 1);
    travel(owner, admitted, START).await?;
    speak(owner, admitted, nihaka, &["hi", "damselfly"]).await?;
    assert_eq!(quantity(h, owner, BUTTERFLY_KIT).await?, 1);
    travel(owner, admitted, REEF_APPROACH).await?;
    loot_venerable_spume(owner, admitted, h, &world.spawns).await?;
    assert_eq!(quantity(h, owner, SPUME).await?, 1);
    travel(owner, admitted, FLOWER_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, FLOWER, 3).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        interact_from(owner, admitted, SPUME, FLOWER_APPROACH, FLOWER, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, SPUME).await?, 0);
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, FLOWER, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, CORAL_FLOWER).await?, 1);
    let lure = interact_from(owner, admitted, 39339, BASIN_APPROACH, BASIN, 1).await?;
    if lure != UseDisposition::Committed {
        let callback = owner
            .callback_content()
            .iter()
            .find(|source| source.key.ends_with("/lovers-damselfly-lure"))
            .ok_or("native damselfly lure callback")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("native damselfly encounter")?;
        let map = owner.bundle_map().ok_or("damselfly World")?;
        let runtime = owner.runtime.lock().await;
        let census = runtime.positioned_melee_census().map_err(debug)?;
        let cells = owner.movement_cells();
        for monster in &encounter.monsters {
            let at = local(monster.position);
            let collision = cells.index().lookup(
                cells.scope(),
                crate::content::LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            );
            let blocked = map.facts.quest_callback_blocked(
                map.overlay.base(),
                crate::map::overlay::TilePos {
                    x: monster.position.x,
                    y: monster.position.y,
                    floor: monster.position.floor,
                },
                false,
            );
            let occupied = census
                .iter()
                .any(|(_, position, _)| position.position() == at);
            eprintln!(
                "damselfly cell {at:?} collision={collision:?} blocked={blocked} occupied={occupied} policy={}",
                runtime.companion_policy(&monster.creature).is_ok(),
            );
        }
    }
    assert_eq!(lure, UseDisposition::Committed);
    assert_eq!(quantity(h, owner, 39339).await?, 0);
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    owner.drain_quest_encounter_deadlines().await;
    let damselfly = {
        let runtime = owner.runtime.lock().await;
        let shown = runtime.visible_entities();
        let subjects = shown
            .creatures
            .iter()
            .filter(|entry| {
                runtime.matches_live_creature_identity(entry.actor, DAMSELFLY.as_bytes())
            })
            .collect::<Vec<_>>();
        assert_eq!(subjects.len(), 3);
        let selected = subjects.into_iter().find(|subject| {
            runtime.read_actor_position(subject.actor).is_ok_and(|position| {
                position.position() == local(at(33708, 32803, 5))
            })
        }).ok_or("the lured damselfly on the east bank")?;
        (
            selected.actor,
            EntityRef {
                identity: selected.actor.placement_identity(),
                generation: selected.generation,
            },
        )
    };
    assert_eq!(
        use_kit(owner, admitted, damselfly.1).await?,
        UseDisposition::Rejected
    );
    travel(owner, admitted, at(33708, 32804, 5)).await?;
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
        .ok_or("damselfly collection clock")?;
    assert_eq!(
        use_kit(owner, admitted, damselfly.1).await?,
        UseDisposition::Committed
    );
    assert!(
        !owner
            .runtime
            .lock()
            .await
            .contains_live_creature(damselfly.0)
    );
    assert_eq!(quantity(h, owner, BUTTERFLY_KIT).await?, 0);
    assert_eq!(quantity(h, owner, CAPTURED_DAMSELFLY).await?, 1);
    travel(owner, admitted, START).await?;
    speak(owner, admitted, nihaka, &["hi", "mission"]).await?;
    assert_eq!(quantity(h, owner, CORAL_FLOWER).await?, 0);
    assert_eq!(quantity(h, owner, CAPTURED_DAMSELFLY).await?, 0);
    assert_eq!(track(h, "lovers-nihaka-omens").await?, 2);
    assert_eq!(track(h, "lovers-married").await?, 1);
    travel(owner, admitted, KUSUMA_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    let kusuma = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(admitted.runtime_actor.ok_or("Kusuma entrant")?)
                .map_err(debug)?
                .position(),
            local(KUSUMA_LANDING)
        );
        runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, KUSUMA.as_bytes()))
            .ok_or("native Kusuma")?
    };
    travel(owner, admitted, KUSUMA_CHEST_APPROACH).await?;
    let gate_revision = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT committed_character_revision::text FROM game_character_quest_tracks
             WHERE track_key = $1 AND value = 1",
        )
        .bind(format!("{TRACK}lovers-kusuma-entered"))
        .fetch_one(&h.pool)
        .await
    };
    let entry_revision = gate_revision().await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, KUSUMA_CHEST, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(gate_revision().await?, entry_revision);
    assert_eq!(track(h, "lovers-kusuma-defeated").await?, 0);
    assert_eq!(quantity(h, owner, 39573).await?, 1);
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, admitted, kusuma, 2501, KUSUMA,
    )
    .await?;
    assert_eq!(track(h, "lovers-kusuma-defeated").await?, 1);
    travel(owner, admitted, KUSUMA_LANDING).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("Kusuma visitor")?)
            .map_err(debug)?
            .position(),
        local(KUSUMA_APPROACH)
    );
    travel(owner, admitted, START).await?;
    speak(owner, admitted, nihaka, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-married").await?, 2);
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
        decode_npc_intent_result, encode_npc_talk_intent,
    };
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
        .ok_or("repeat wedding report clock")?;
    let command = admitted.continuity.next_command_id;
    let repeated_report = [(command, "hi"), (command + 1, "mission")]
        .into_iter()
        .map(|(id, text)| {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: nihaka,
                text: text.into(),
            }).map_err(debug)?;
            Ok((id, COMMAND_TYPE_NPC_TALK_INTENT, payload))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let replies = wire_commands(owner, admitted, repeated_report).await?;
    let replies = replies.iter().map(|reply| decode_npc_intent_result(reply).map_err(debug))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(replies, [NpcIntentDisposition::Ok, NpcIntentDisposition::Rejected]);
    assert_eq!(quantity(h, owner, 39754).await?, 1);
    assert_eq!(
        quantity(h, owner, 39573).await?,
        1,
        "the brooch is kept for the stolen eggs"
    );
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Star-Crossed Lovers",
        true,
    )
    .await?;
    assert!(journal.contains("Kusuma"), "{journal}");
    Ok(())
}

async fn loot_venerable_spume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    spawn: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::quick_loot::{
        QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
    };

    let target = {
        let mut runtime = owner.runtime.lock().await;
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("Marapur native content")?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let source = crate::map::boot::table_activation_spawns_with_eligibility(
            spawn,
            |key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            },
            |key| runtime.bundle_spawn_eligibility(key),
        )
        .ok_or("activation spawn policy for the Venerable Foam Stalker")?;
        assert_eq!(
            runtime
                .begin_activation_spawn_sources(source)
                .map_err(debug)?,
            1
        );
        let started = runtime.realize_activation_spawn_window(0).map_err(debug)?;
        assert_eq!((started.realized, started.remaining), (1, 0));
        runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| {
                runtime.matches_live_creature_identity(*actor, VENERABLE.as_bytes())
                    && runtime.creature_spawn_cell(*actor) == Some(local(REEF))
            })
            .ok_or("Venerable Foam Stalker from the compiled World")?
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, target, 2500, VENERABLE,
    )
    .await?;
    let (spume, corpse): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT item_instance_id, parent_item_instance_id
         FROM game_item_corpse_container_entries JOIN game_item_instances USING(item_instance_id)
         WHERE definition_production_key='oteryn:item.tibia.i39240' AND lifecycle=1",
    )
    .fetch_one(&h.pool)
    .await?;
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    let (status, response) = owner
        .execute_quick_loot(
            *admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 2502,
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
        .ok_or("native Spume corpse loot")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(
        decode_quick_loot_result(&response)
            .map_err(debug)?
            .items
            .contains(&QuickLootItemResult {
                item: *spume.as_bytes(),
                accepted: true
            },)
    );
    Ok(())
}
