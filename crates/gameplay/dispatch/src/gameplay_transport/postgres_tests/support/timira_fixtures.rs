use super::classic_quests_fixtures::{install_published, talk, travel};
use super::fixture::{Harness, debug};
use super::pressure_plate_sewer_fixtures::{VisibleMapUse, use_visible_map_target};
use super::qengine_outfit_stories_fixtures::{
    earn_native_encounter_level, seed_quest_prerequisites,
};
use super::quest_world_callbacks_fixtures::{
    input_item, local, native_journal_description_and_resume,
};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::{enable_native_views, interact_from, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::world_respawns::timira_water;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use std::time::Duration;

pub(super) const VARIANT: &str = "timira";

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
const TIMIRA: &str = "oteryn:creature.timira_the_many_headed";
const EMPTY_BUCKET: u32 = 39242;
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
const SPARKLES: Position = pos(33796, 32682, -10);
const SPARKLE_APPROACH: Position = pos(33795, 32682, -10);
const SHARDS: Position = pos(33798, 32689, -10);
const SHARDS_APPROACH: Position = pos(33797, 32689, -10);
const FIRST_PASSAGE: Position = pos(33787, 32698, -10);
const DARK_ROOM: Position = pos(33790, 32706, -9);
const DARK_CRYSTAL: Position = pos(33797, 32712, -9);
const CRYSTAL_APPROACH: Position = pos(33796, 32712, -9);
const SECOND_PASSAGE: Position = pos(33804, 32705, -9);
const BOSS_ROOM: Position = pos(33810, 32705, -9);
const BOSS: Position = pos(33815, 32703, -9);
const EXIT_APPROACH: Position = pos(33816, 32709, -9);
const EXIT_LANDING: Position = pos(33804, 32702, -7);
const NILAVARNA_APPROACH: Position = pos(33729, 32825, -6);

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        start,
        &[
            LEVER_ROOM,
            WATER_ROOM,
            SHARDS,
            FIRST_PASSAGE,
            DARK_ROOM,
            DARK_CRYSTAL,
            BOSS_ROOM,
            EXIT_APPROACH,
            NILAVARNA_APPROACH,
        ],
    )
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

async fn fill_bucket(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<UseDisposition> {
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
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    earn_native_encounter_level(owner, admitted, 250).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let definition = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides progress pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(STORY.into(), 9)], 128).await?;
    super::qc_pinned_world::seed_unfinished_state(
        h,
        QUEST,
        &oteryn_world_bundle::npc::hex(&definition),
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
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
    travel(owner, admitted, FIRST_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::South, FIRST_PASSAGE).await?;

    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: WATER_ROOM,
            item: "oteryn:item.tibia.i39242".into(),
            count: 1,
        },
        836,
        true,
    )
    .await?;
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
    travel(owner, admitted, FIRST_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::South, DARK_ROOM).await?;
    assert_eq!(track("timira-room").await?, 2);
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
    travel(owner, admitted, SECOND_PASSAGE).await?;
    do_step(owner, admitted, StepDirection::North, BOSS_ROOM).await?;
    let boss = {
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
            .ok_or("Timira's admitted boss")?
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(owner, admitted, boss, 9250, TIMIRA)
        .await?;
    assert_eq!(track("timira-defeated").await?, 1);
    assert_eq!(track("story").await?, 10);
    travel(owner, admitted, EXIT_APPROACH).await?;
    do_step(owner, admitted, StepDirection::South, EXIT_LANDING).await?;

    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [nilavarna] = install_published(owner, admitted, ["oteryn:npc.nilavarna"], &npcs).await?;
    travel(owner, admitted, NILAVARNA_APPROACH).await?;
    let next = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, next, "hi").await?;
    let next = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, next, "mission").await?;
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
