use super::classic_quests_fixtures::{install_published, travel};
use super::fixture::{Harness, debug};
use super::pressure_plate_sewer_fixtures::{
    VisibleMapUse, pick_up_visible_map_item, use_visible_map_target,
};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::{
    enable_native_views, interact_from, quantity, quantity_for, speak_quest_wire,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::world_respawns::timira_water;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

pub(super) const VARIANT: &str = "timira";
pub(super) const ENDING_VARIANT: &str = "timira-ending";
pub(super) const SHORE_VARIANT: &str = "timira-shore";
pub(super) const WAVES_VARIANT: &str = "timira-waves";
pub(super) const BONUS_VARIANT: &str = "timira-bonus";
pub(super) const PARTY_VARIANT: &str = "timira-party";

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
const TIMIRA: &str = "oteryn:creature.timira_the_many_headed";
const EMPTY_BUCKET: u32 = 39242;
const DIRTY_BUCKET: u32 = 39243;
const SPARKLING_BUCKET: u32 = 39244;

const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}
const fn tile(at: Position) -> TilePos {
    TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

pub(super) const ENTRY_APPROACH: Position = pos(33804, 32700, -7);
const LEVER_ROOM: Position = pos(33806, 32700, -8);
const LEVER_APPROACH: Position = pos(33809, 32702, -8);
const LEVER: Position = pos(33810, 32702, -8);
const WATER_ROOM: Position = pos(33787, 32680, -10);
const BUCKET: Position = pos(33796, 32685, -10);
const BUCKET_APPROACH: Position = pos(33795, 32685, -10);
const SPARKLES: Position = pos(33796, 32682, -10);
const SPARKLE_APPROACH: Position = pos(33795, 32682, -10);
const SHORE: Position = pos(33792, 32679, -10);
pub(super) const SHORE_APPROACH: Position = pos(33791, 32679, -10);
const SHARDS: Position = pos(33798, 32689, -10);
const SHARDS_APPROACH: Position = pos(33797, 32689, -10);
const FIRST_PASSAGE: Position = pos(33787, 32698, -10);
const DARK_ROOM: Position = pos(33790, 32706, -9);
const DARK_CRYSTAL: Position = pos(33797, 32712, -9);
pub(super) const CRYSTAL_APPROACH: Position = pos(33796, 32712, -9);
const SECOND_PASSAGE: Position = pos(33804, 32705, -9);
const BOSS_ROOM: Position = pos(33810, 32705, -9);
const BOSS: Position = pos(33815, 32703, -9);
const EXIT_APPROACH: Position = pos(33816, 32709, -9);
const EXIT_LANDING: Position = pos(33804, 32702, -7);
const EJECTION: Position = pos(33810, 32699, -8);
const NILAVARNA_APPROACH: Position = pos(33729, 32825, -6);
pub(super) const SECTORS: [Position; 11] = [
    ENTRY_APPROACH, LEVER_ROOM, WATER_ROOM, SHARDS, FIRST_PASSAGE, DARK_ROOM, DARK_CRYSTAL,
    BOSS_ROOM, BOSS, EXIT_APPROACH, NILAVARNA_APPROACH,
];

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, start, &SECTORS)
}

async fn use_source(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
) -> TestResult<UseDisposition> {
    let object = object_target(owner, tile(target), 1)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &object).await
}

async fn do_step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    expected: Position,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    let actor = admitted.runtime_actor.ok_or("Timira explorer")?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    if before.position() == local(expected) {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("Timira movement clock")?;
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Blocked
        );
    } else {
        step(owner, admitted, command, direction).await?;
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(expected),
    );
    Ok(())
}

async fn take_native_bucket(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

    travel(owner, admitted, BUCKET_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        pick_up_visible_map_item(
            owner,
            admitted,
            command,
            tile(BUCKET),
            u16::try_from(EMPTY_BUCKET)?,
        )
        .await?,
        ItemMoveOutcome::Moved,
    );
    Ok(())
}

async fn fill_bucket(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(1))
        .ok_or("Timira bucket use clock")?;
    let world = owner.bundle_map().ok_or("Timira World")?;
    let runtime = owner.runtime.lock().await;
    // The world owner's exact visibility edge, independent of test execution speed.
    let waiting = timira_water::sync(&runtime, world, Some(16_000));
    assert_eq!(waiting, Some(2_000));
    drop(runtime);
    let tool = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i39242", "definition-r1"))
        .ok_or("native empty bucket")?;
    let command = admitted.continuity.next_command_id;
    let (reply, _) = use_visible_map_target(
        owner,
        admitted,
        command,
        VisibleMapUse {
            position: tile(SPARKLES),
            appearance: 1722,
            require_handle: true,
            tool: Some(tool),
        },
    )
    .await?;
    decode_use_result(&reply).map_err(debug)
}

async fn has_red_shield(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<bool> {
    let actor = admitted.runtime_actor.ok_or("Timira participant")?;
    let view = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("Timira native entities")?;
    let entity = view
        .entities
        .iter()
        .find(|entry| entry.identity == actor.placement_identity())
        .ok_or("Timira participant in native view")?;
    Ok(entity
        .source_icons
        .iter()
        .any(|icon| (icon.category, icon.id, icon.count) == (0, 10, 1)))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    journey(owner, admitted, h, false).await
}

pub(super) async fn exercise_chests(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    journey(owner, admitted, h, true).await
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    chests: bool,
) -> TestResult {
    prepare_trial(owner, admitted, h, &[]).await?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [nilavarna] = install_published(owner, admitted, ["oteryn:npc.nilavarna"], &npcs).await?;
    run_trial(owner, admitted, h, nilavarna, chests).await
}

pub(super) async fn continue_after_reef_hunt(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    nilavarna: EntityRef,
) -> TestResult {
    travel(owner, admitted, ENTRY_APPROACH).await?;
    run_trial(owner, admitted, h, nilavarna, true).await
}

async fn run_trial(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    nilavarna: EntityRef,
    chests: bool,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::Room;
    let track =
        |suffix: &str| {
            sqlx::query_scalar::<_, i64>(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)"
    ).bind(format!("oteryn:quest-progress/authored/within-the-tides/{suffix}")).fetch_one(&h.pool)
        };

    do_step(owner, admitted, StepDirection::West, LEVER_ROOM).await?;
    travel(owner, admitted, LEVER_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, LEVER).await?,
        UseDisposition::Committed
    );
    assert_eq!(track("timira-room").await?, 1);
    if chests { assert!(!chest_visible(owner, Room::Water)?); }
    travel(owner, admitted, FIRST_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::South, FIRST_PASSAGE).await?;

    take_native_bucket(owner, admitted).await?;
    for poured in 1..=5 {
        travel(owner, admitted, SPARKLE_APPROACH).await?;
        assert_eq!(
            fill_bucket(owner, admitted).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, EMPTY_BUCKET).await?, 0);
        assert_eq!(quantity(h, owner, SPARKLING_BUCKET).await?, 1);
        assert_eq!(
            interact_from(
                owner,
                admitted,
                SPARKLING_BUCKET,
                SHARDS_APPROACH,
                SHARDS,
                1
            )
            .await?,
            UseDisposition::Committed,
        );
        assert_eq!(track("timira-water").await?, poured);
        assert_eq!(quantity(h, owner, EMPTY_BUCKET).await?, 1);
    }
    if chests { collect_chest(owner, admitted, h, Room::Water).await?; }
    travel(owner, admitted, FIRST_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::South, DARK_ROOM).await?;
    assert_eq!(track("timira-room").await?, 2);
    if chests { assert!(!chest_visible(owner, Room::Corruption)?); }
    travel(owner, admitted, SECOND_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::North, SECOND_PASSAGE).await?;

    travel(owner, admitted, CRYSTAL_APPROACH).await?;
    assert!(!has_red_shield(owner, admitted).await?);
    for charged in 1..=5 {
        assert_eq!(
            use_source(owner, admitted, DARK_CRYSTAL).await?,
            UseDisposition::Committed
        );
        assert_eq!(track("timira-corruption").await?, charged);
        assert_eq!(has_red_shield(owner, admitted).await?, charged < 5);
        if charged == 1 {
            assert_eq!(
                use_source(owner, admitted, DARK_CRYSTAL).await?,
                UseDisposition::Rejected
            );
            assert_eq!(track("timira-corruption").await?, 1);
        }
        if charged < 5 {
            tokio::time::sleep(Duration::from_secs(8)).await;
            assert!(!has_red_shield(owner, admitted).await?);
        }
    }
    if chests { collect_chest(owner, admitted, h, Room::Corruption).await?; }
    travel(owner, admitted, SECOND_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::North, BOSS_ROOM).await?;
    let boss = admitted_timira(owner).await?;
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, admitted, boss, 9250, TIMIRA,
    ).await?;
    assert_eq!(track("timira-defeated").await?, 1);
    assert_eq!(track("story").await?, 10);
    owner.drain_quest_encounter_deadlines().await;
    assert!(see_peaceful_timira(owner, admitted).await?);

    travel(owner, admitted, EXIT_APPROACH).await?;
    do_step(owner, admitted, StepDirection::South, EXIT_LANDING).await?;

    travel(owner, admitted, NILAVARNA_APPROACH).await?;
    speak_quest_wire(owner, admitted, nilavarna, &["hi", "mission"]).await?;
    assert_eq!(track("story").await?, 11);
    assert_eq!(quantity(h, owner, 39548).await?, 1);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Timira the Many-Headed",
        true,
    )
    .await?;
    assert!(journal.contains("Colourful Water Lily"), "{journal}");
    Ok(())
}

async fn admitted_timira(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<crate::foundation::ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .find(|(actor, at, _)| {
            at.position() == local(BOSS)
                && runtime.matches_live_creature_identity(*actor, TIMIRA.as_bytes())
        })
        .map(|(actor, _, _)| actor)
        .ok_or_else(|| "Timira's admitted boss".into())
}

async fn see_peaceful_timira(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<bool> {
    let player = admitted.runtime_actor.ok_or("Timira participant")?;
    let npc = {
        let runtime = owner.runtime.lock().await;
        let mut matches = runtime.visible_entities().npcs.into_iter().filter_map(|npc| {
            (runtime.npc_key(npc.actor) == Some("oteryn:npc.timira"))
                .then_some(npc.actor.placement_identity())
        });
        let id = matches.next();
        assert!(matches.next().is_none(), "duplicate peaceful Timira");
        id
    };
    let Some(npc) = npc else {
        return Ok(false);
    };
    let view = owner
        .observe_channel_entities(player)
        .await
        .ok_or("native Timira presence")?;
    Ok(view.entities.iter().any(|entry| entry.identity == npc))
}

fn timira_track(suffix: &str) -> String {
    format!("oteryn:quest-progress/authored/within-the-tides/{suffix}")
}

async fn prepare_trial(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    prerequisites: &[(&str, i64)],
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let definition = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides progress pin")?;
    let tracks = std::iter::once((STORY.into(), 9))
        .chain(prerequisites.iter().map(|&(track, value)| (timira_track(track), value)))
        .collect::<Vec<_>>();
    seed_quest_prerequisites(h, owner, admitted, &tracks, 128).await?;
    super::qc_pinned_world::seed_unfinished_state(
        h,
        QUEST,
        &oteryn_world_bundle::npc::hex(&definition),
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

pub(super) async fn exercise_ending(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_trial(owner, admitted, h, &[("timira-room", 2), ("timira-corruption", 4)]).await?;
    assert_eq!(use_source(owner, admitted, DARK_CRYSTAL).await?, UseDisposition::Committed);
    travel(owner, admitted, SECOND_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::North, BOSS_ROOM).await?;
    assert!(!see_peaceful_timira(owner, admitted).await?);
    let boss = admitted_timira(owner).await?;
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, admitted, boss, 9251, TIMIRA,
    ).await?;
    owner.drain_quest_encounter_deadlines().await;
    assert!(see_peaceful_timira(owner, admitted).await?);
    owner.clock_origin = owner.clock_origin.checked_sub(Duration::from_secs(60))
        .ok_or("Timira's victory deadline clock")?;
    owner.drain_quest_encounter_deadlines().await;
    assert!(!see_peaceful_timira(owner, admitted).await?);
    let actor = admitted.runtime_actor.ok_or("Timira participant")?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        local(EJECTION),
    );
    let stage: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
    ).bind(STORY).fetch_one(&h.pool).await?;
    assert_eq!(stage, 10);
    Ok(())
}

pub(super) async fn exercise_ordinary_water(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_trial(owner, admitted, h, &[("timira-room", 1)]).await?;
    take_native_bucket(owner, admitted).await?;

    let world = owner.bundle_map().ok_or("Timira World")?;
    let runtime = owner.runtime.lock().await;
    assert_eq!(timira_water::sync(&runtime, world, Some(18_000)), Some(6_000));
    drop(runtime);
    assert_eq!(
        interact_from(owner, admitted, EMPTY_BUCKET, SHORE_APPROACH, SHORE, 1).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, DIRTY_BUCKET).await?, 1);
    assert_eq!(quantity(h, owner, EMPTY_BUCKET).await?, 0);
    assert_eq!(quantity(h, owner, SPARKLING_BUCKET).await?, 0);
    // The ordinary conversion handler only accepts gathering hotkeys
    // (item_craft/conversion.rs). Its unsupported definition requires resync.
    assert_eq!(
        interact_from(owner, admitted, DIRTY_BUCKET, SHARDS_APPROACH, SHARDS, 1).await?,
        UseDisposition::StaleState,
    );
    assert_eq!(quantity(h, owner, DIRTY_BUCKET).await?, 1);

    // Also use the actual inventory handle on the very same crystal.
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let bucket = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &format!("oteryn:item.tibia.i{DIRTY_BUCKET}"), "definition-r1"))
        .ok_or("native dirty bucket")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(bucket),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(object_target(owner, tile(SHARDS), 1)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin = owner.clock_origin.checked_sub(Duration::from_secs(2))
        .ok_or("Timira bucket use clock")?;
    let (next, result, _) = super::item_craft_fixtures::exchange(
        owner, *admitted, admitted.continuity.next_command_id, &payload, Some(bucket),
    ).await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::NothingToUse);
    assert_eq!(quantity(h, owner, DIRTY_BUCKET).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, DIRTY_BUCKET, SHORE_APPROACH, SHORE, 1).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, DIRTY_BUCKET).await?, 0);
    assert_eq!(quantity(h, owner, EMPTY_BUCKET).await?, 1);
    let pours: i64 = sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
    )
    .bind(timira_track("timira-water"))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(pours, 0);
    Ok(())
}

pub(super) async fn exercise_waves(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::foundation::ExactActorRef;

    const ROGUE: &str = "oteryn:creature.rogue_naga";
    const CORRUPT: &str = "oteryn:creature.corrupt_naga";
    async fn census(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        area: Position,
        species: &str,
    ) -> TestResult<Vec<ExactActorRef>> {
        let runtime = owner.runtime.lock().await;
        Ok(runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .filter(|(actor, at, _)| {
                at.position().floor == -i16::from(area.floor)
                    && runtime.matches_live_creature_identity(*actor, species.as_bytes())
            })
            .map(|(actor, _, _)| actor)
            .collect())
    }

    prepare_trial(owner, admitted, h, &[]).await?;
    travel(owner, admitted, LEVER_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, LEVER).await?,
        UseDisposition::Committed
    );
    let living = census(owner, WATER_ROOM, ROGUE).await?;
    let corrupt = census(owner, WATER_ROOM, CORRUPT).await?;
    assert_eq!(living.len(), 3);
    assert_eq!(corrupt.len(), 3);
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, living[0], 9290, ROGUE,
    ).await?;
    assert_eq!(census(owner, WATER_ROOM, ROGUE).await?.len(), 2);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(1))
        .ok_or("Timira's wave clock")?;
    owner.drain_quest_encounter_deadlines().await;
    let after = census(owner, WATER_ROOM, ROGUE).await?;
    assert_eq!(after.len(), 3);
    assert!(!after.contains(&living[0]));
    assert!(after.contains(&living[1]) && after.contains(&living[2]));
    assert_eq!(census(owner, WATER_ROOM, CORRUPT).await?, corrupt);

    // Start at the last pour to exercise the real passage projection while
    // the full trial separately covers collecting all five buckets.
    let filled_at: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool).await?;
    seed_quest_prerequisites(
        h, owner, admitted,
        &[(timira_track("timira-water"), 4), (timira_track("timira-fill-at"), filled_at)],
        250,
    ).await?;
    super::nihaka_fixtures::carried_prerequisites(owner, admitted, SHARDS_APPROACH, &[SPARKLING_BUCKET]).await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    assert_eq!(
        interact_from(owner, admitted, SPARKLING_BUCKET, SHARDS_APPROACH, SHARDS, 1).await?,
        UseDisposition::Committed,
    );
    travel(owner, admitted, FIRST_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::South, DARK_ROOM).await?;
    owner.drain_quest_encounter_deadlines().await;
    for species in [ROGUE, CORRUPT] {
        assert!(census(owner, WATER_ROOM, species).await?.is_empty());
        assert_eq!(census(owner, DARK_ROOM, species).await?.len(), 3);
    }
    Ok(())
}


fn chest_visible(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    room: oteryn_gameplay_quests::quest::world_callbacks::timira_chest::Room,
) -> TestResult<bool> {
    use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::APPEARANCE;
    let world = owner.bundle_map().ok_or("Timira chest World")?;
    let view = crate::map::view::compose_tile(&world.overlay, &world.facts.pinned(), tile(room.position()))
        .map_err(debug)?.ok_or("Timira chest tile")?;
    Ok(view.entries.iter().any(|entry| entry.facts.appearance_id == APPEARANCE))
}

async fn collect_chest(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    room: oteryn_gameplay_quests::quest::world_callbacks::timira_chest::Room,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::{self, APPEARANCE, Room};
    let approach = match room {
        Room::Water => pos(33789, 32698, -10),
        Room::Corruption => pos(33802, 32704, -9),
    };
    assert!(chest_visible(owner, room)?);
    travel(owner, admitted, approach).await?;
    let first_command = admitted.continuity.next_command_id;
    for outcome in [UseDisposition::Committed, UseDisposition::Rejected] {
        owner.clock_origin = owner.clock_origin.checked_sub(Duration::from_secs(2))
            .ok_or("Timira chest use clock")?;
        let command = admitted.continuity.next_command_id;
        let (reply, _) = use_visible_map_target(owner, admitted, command, VisibleMapUse {
            position: tile(room.position()), appearance: APPEARANCE, require_handle: true, tool: None,
        }).await?;
        assert_eq!(decode_use_result(&reply).map_err(debug)?, outcome);
    }
    let character = admitted
        .item_fence
        .ok_or("Timira chest claimant")?
        .character_id;
    let rewards: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, r.quantity
         FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)
         WHERE r.character_id=encode($1,'hex')::uuid AND r.game_session_id=encode($2,'hex')::uuid
           AND r.command_id >= $3::text::numeric AND r.command_id < $4::text::numeric",
    )
    .bind(character.as_bytes().as_slice())
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(first_command.to_string())
    .bind(admitted.continuity.next_command_id.to_string())
    .fetch_all(&h.pool)
    .await?;
    let [(item, 1)] = rewards.as_slice() else {
        return Err(format!("one Timira chest reward for {room:?}, got {rewards:?}").into());
    };
    let appearance: u16 = item.strip_prefix("oteryn:item.tibia.i").ok_or("Timira reward key")?.parse()?;
    assert!([0, timira_chest::VISIBLE_CHANCE_BOUND - 1].into_iter()
        .filter_map(timira_chest::pool)
        .any(|pool| pool.contains(&appearance)));
    Ok(())
}

pub(super) async fn exercise_party(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::Room;
    const PEER_LEVER: Position = pos(33808, 32702, -8);
    const PEER_WATER: Position = pos(33788, 32680, -10);
    const DARK_STAND: [Position; 2] = [pos(33790, 32707, -9), pos(33789, 32706, -9)];
    const BOSS_STAND: Position = pos(33811, 32705, -9);

    prepare_trial(owner, leader, h, &[]).await?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [nilavarna] = install_published(owner, leader, ["oteryn:npc.nilavarna"], &npcs).await?;
    let _source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let mut peer = super::maior_native_fixtures::peer(owner, h, leader).await?;
    owner.admit_premium(super::fixture::id(63), peer.game_session_id);
    assert!(owner.session_premium_gate(peer.game_session_id).await.premium_current());
    let character = peer.item_fence.ok_or("Timira peer fence")?.character_id;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides progress pin")?;
    seed_quest_prerequisites(h, owner, &peer, &[(STORY.into(), 9)], 127).await?;
    super::qc_pinned_world::seed_unfinished_state_for(
        h,
        *character.as_bytes(),
        QUEST,
        &oteryn_world_bundle::npc::hex(&pin),
    )
    .await?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("Timira starter equipment content")?;
    let fence = owner
        .current_quest_fence(peer.game_session_id)
        .await
        .map_err(|()| "Timira peer equipment fence")?
        .ok_or("Timira peer equipment fence")?;
    let backpack = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    assert!(matches!(
        owner
            .root
            .grant_starter_items(
                owner.character,
                owner.holder,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &backpack,
            )
            .await
            .map_err(debug)?,
        crate::durability::starter_grant::StarterGrantOutcome::Minted(_)
    ));
    super::nihaka_fixtures::carried_prerequisites(owner, &peer, PEER_LEVER, &[EMPTY_BUCKET])
        .await?;
    owner
        .refresh_quest_session(peer.game_session_id, true)
        .await;
    travel(owner, &peer, PEER_LEVER).await?;
    travel(owner, leader, LEVER_APPROACH).await?;
    assert_eq!(
        use_source(owner, leader, LEVER).await?,
        UseDisposition::Committed
    );
    let peer_actor = peer.runtime_actor.ok_or("Timira peer actor")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(peer_actor)
            .map_err(debug)?
            .position(),
        local(PEER_WATER)
    );
    assert!(!chest_visible(owner, Room::Water)?);
    take_native_bucket(owner, leader).await?;

    for poured in 1..=15 {
        let (player, stand) = if poured % 2 == 1 {
            (&mut *leader, WATER_ROOM)
        } else {
            (&mut peer, PEER_WATER)
        };
        travel(owner, player, SPARKLE_APPROACH).await?;
        assert_eq!(
            fill_bucket(owner, player).await?,
            UseDisposition::Committed,
            "fill {poured}"
        );
        assert_eq!(
            interact_from(owner, player, SPARKLING_BUCKET, SHARDS_APPROACH, SHARDS, 1).await?,
            UseDisposition::Committed,
            "pour {poured}"
        );
        travel(owner, player, stand).await?;
        if poured == 14 {
            assert!(!chest_visible(owner, Room::Water)?);
            travel(owner, leader, FIRST_PASSAGE).await?;
            do_step(owner, leader, StepDirection::South, FIRST_PASSAGE).await?;
        }
    }
    collect_chest(owner, leader, h, Room::Water).await?;
    travel(owner, leader, WATER_ROOM).await?;
    collect_chest(owner, &mut peer, h, Room::Water).await?;
    for (player, stand) in [(&mut *leader, DARK_STAND[0]), (&mut peer, DARK_STAND[1])] {
        travel(owner, player, FIRST_PASSAGE).await?;
        do_step(owner, player, StepDirection::South, DARK_ROOM).await?;
        travel(owner, player, stand).await?;
    }
    assert!(!chest_visible(owner, Room::Corruption)?);

    for round in 0..5 {
        for (player, stand) in [(&mut *leader, DARK_STAND[0]), (&mut peer, DARK_STAND[1])] {
            travel(owner, player, CRYSTAL_APPROACH).await?;
            let final_charge = round == 4 && stand == DARK_STAND[1];
            assert_eq!(
                use_source(owner, player, DARK_CRYSTAL).await?,
                UseDisposition::Committed
            );
            assert_eq!(has_red_shield(owner, player).await?, !final_charge);
            if round == 0 {
                assert_eq!(
                    use_source(owner, player, DARK_CRYSTAL).await?,
                    UseDisposition::Rejected
                );
            }
            travel(owner, player, stand).await?;
            if round == 4 && stand == DARK_STAND[0] {
                assert!(!chest_visible(owner, Room::Corruption)?);
                travel(owner, player, SECOND_PASSAGE).await?;
                do_step(owner, player, StepDirection::North, SECOND_PASSAGE).await?;
                travel(owner, player, stand).await?;
            }
        }
        if round < 4 {
            tokio::time::sleep(Duration::from_secs(8)).await;
        }
    }
    collect_chest(owner, leader, h, Room::Corruption).await?;
    travel(owner, leader, DARK_STAND[0]).await?;
    collect_chest(owner, &mut peer, h, Room::Corruption).await?;
    travel(owner, leader, SECOND_PASSAGE).await?;
    do_step(owner, leader, StepDirection::North, BOSS_ROOM).await?;
    let boss = admitted_timira(owner).await?;
    travel(owner, leader, BOSS_STAND).await?;
    travel(owner, &peer, SECOND_PASSAGE).await?;
    do_step(owner, &mut peer, StepDirection::North, BOSS_ROOM).await?;
    assert_eq!(admitted_timira(owner).await?, boss);
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, leader, boss, 9260, TIMIRA,
    )
    .await?;
    let leader_character = leader.item_fence.ok_or("Timira leader fence")?.character_id;
    let credited = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM game_character_quest_tracks
         WHERE track_key=$1 AND value=1
           AND character_id IN (encode($2,'hex')::uuid, encode($3,'hex')::uuid)",
    )
    .bind(timira_track("timira-defeated"))
    .bind(leader_character.as_bytes().as_slice())
    .bind(character.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(credited, 2);
    owner.drain_quest_encounter_deadlines().await;
    for (player, name) in [(&*leader, "leader"), (&peer, "peer")] {
        if !see_peaceful_timira(owner, player).await? {
            let spells = owner.states.spell_states.lock().await;
            let ending = spells.timira_ending.lock().map_err(debug)?;
            return Err(format!(
                "{name} cannot see peaceful Timira at owner time {}: {ending:?}",
                owner.owner_now().get()
            ).into());
        }
    }
    for (player, character, after_report) in [
        (&mut *leader, leader_character, Some(ENTRY_APPROACH)),
        (&mut peer, character, None),
    ] {
        let progress = owner.root.read_character_quest_state(owner.character, character).await.map_err(debug)?;
        assert_eq!(progress.tracks().get(STORY), Some(&10));
        travel(owner, player, EXIT_APPROACH).await?;
        do_step(owner, player, StepDirection::South, EXIT_LANDING).await?;
        travel(owner, player, NILAVARNA_APPROACH).await?;
        speak_quest_wire(owner, player, nilavarna, &["hi", "mission"]).await?;
        assert_eq!(quantity_for(h, owner, character.as_bytes(), 39548).await?, 1);
        if let Some(away) = after_report {
            travel(owner, player, away).await?;
        }
    }
    Ok(())
}
