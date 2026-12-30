use super::classic_quests_fixtures::{install_published, talk, travel};
use super::fixture::{Harness, debug};
use super::pressure_plate_sewer_fixtures::{VisibleMapUse, use_visible_map_target};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions;
use super::quest_world_callbacks_fixtures::{
    input_item, local, native_journal_description_and_resume,
};
use super::questpc8_authored_programmes_fixtures::step;
use super::shards_research_fixtures::{enable_native_views, interact_from, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, OwnerDamageCommand};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::moonsnow::FLOCK;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const QUEST: &str = "oteryn:quest.authored.shards_of_a_broken_moon_quest";
const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
const BOSS: &str = "oteryn:creature.the_moonsnow_magnolia";
const BIRD: &str = "oteryn:creature.furious_jaracal";

const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const VARIANT: &str = "magnolia";
pub(super) const START: Position = pos(33901, 32717, -9);
const ROOM: Position = pos(33929, 32764, -9);
const PRINCESS: Position = pos(33929, 32758, -9);
const WALL: Position = pos(33929, 32749, -9);
const WALL_APPROACH: Position = pos(33929, 32750, -9);
const TORCH: Position = pos(33934, 32757, -9);
const TORCH_APPROACH: Position = pos(33933, 32757, -9);
const ICICLES: Position = pos(33925, 32758, -9);
const ICICLES_APPROACH: Position = pos(33926, 32758, -9);
const SHAFT: Position = pos(33929, 32745, -9);
const SHAFT_APPROACH: Position = pos(33929, 32746, -9);
const NILAVARNA: Position = pos(33729, 32825, -6);
pub(super) const ROUTE_SECTORS: [Position; 4] = [START, ROOM, WALL, NILAVARNA];

pub(super) fn full_journey_capacity() -> usize {
    // The journey retains its nine NPCs and earlier defeats alongside the live encounter.
    16 + FLOCK.flock_limit
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, start, &ROUTE_SECTORS)
}

async fn visible_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
    appearance: u16,
    tool: Option<u32>,
) -> TestResult<UseDisposition> {
    // One actor's world actions are 200 ms apart; the walk here can take less.
    tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
    let tool = tool
        .map(|tool| {
            owner
                .active_generation
                .and_then(|generation| generation.native_gameplay())
                .and_then(|native| native.item_index())
                .and_then(|index| {
                    index.definition_ref(
                        "Item",
                        &format!("oteryn:item.tibia.i{tool}"),
                        "definition-r1",
                    )
                })
                .ok_or("native escape tool")
        })
        .transpose()?;
    let command = admitted.continuity.next_command_id;
    let (bytes, _) = use_visible_map_target(
        owner,
        admitted,
        command,
        VisibleMapUse {
            position: TilePos {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
            appearance,
            require_handle: true,
            tool,
        },
    )
    .await?;
    decode_use_result(&bytes).map_err(debug)
}

async fn creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    at: Position,
) -> TestResult<ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .find(|(actor, position, _)| {
            position.position() == local(at)
                && runtime.matches_live_creature_identity(*actor, key.as_bytes())
        })
        .map(|(actor, _, _)| actor)
        .ok_or_else(|| format!("native {key} at {at:?}").into())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    seed_quest_prerequisites_and_completions(
        h,
        owner,
        admitted,
        &[(STORY.into(), 17)],
        &[
            "oteryn:quest.grimvale_quest".into(),
            "oteryn:quest.within_the_tides_quest".into(),
        ],
        113,
    )
    .await?;
    let digest = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Shards of a Broken Moon definition")?;
    super::qc_pinned_world::seed_unfinished_state(
        h,
        QUEST,
        &oteryn_world_bundle::npc::hex(&digest),
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [nilavarna] = install_published(owner, admitted, ["oteryn:npc.nilavarna"], &npcs).await?;
    finish(owner, admitted, h, nilavarna).await
}

async fn suppress_reinforcement(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::map::view::MapFacts;

    let cell = |i: usize| -> TestResult<Position> {
        let (x, y) = FLOCK.flock_cells[i];
        Ok(pos(
            x.try_into()?,
            y.try_into()?,
            (-FLOCK.floor).try_into()?,
        ))
    };
    let visible = |owner: &ComposedFreshAdmission<'_, '_, '_>, at: Position| -> TestResult<bool> {
        Ok(owner
            .bundle_map()
            .ok_or("portal map")?
            .facts
            .movement_items(TilePos {
                x: at.x,
                y: at.y,
                floor: at.floor,
            })
            .iter()
            .any(|entry| entry.facts.appearance_id == FLOCK.portal))
    };
    owner.drain_quest_encounter_deadlines().await;
    let closed = cell(0)?;
    let open = cell(1)?;
    assert!(visible(owner, closed)? && visible(owner, open)?);
    travel(
        owner,
        admitted,
        Position {
            x: closed.x + 1,
            ..closed
        },
    )
    .await?;
    for _ in 0..2 {
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::West).await?;
        assert!(!visible(owner, closed)?);
        assert!(
            visible(owner, open)?,
            "a repeated step cannot close another portal"
        );
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::East).await?;
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_micros(FLOCK.flock_delay_us))
        .ok_or("reinforcement clock")?;
    owner.drain_quest_encounter_deadlines().await;
    assert!(creature(owner, BIRD, closed).await.is_err());
    creature(owner, BIRD, open).await?;
    let runtime = owner.runtime.lock().await;
    let birds = runtime
        .positioned_melee_census()
        .map_err(debug)?
        .iter()
        .filter(|(actor, _, _)| runtime.matches_live_creature_identity(*actor, BIRD.as_bytes()))
        .count();
    assert_eq!(
        birds,
        FLOCK.flock_limit - 1,
        "no substitute spawn for a sealed portal"
    );
    Ok(())
}

pub(super) async fn finish(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    nilavarna: EntityRef,
) -> TestResult {
    let track = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
        )
        .bind(STORY)
        .fetch_one(&h.pool)
    };
    assert_eq!(track().await?, 17);
    travel(owner, admitted, START).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    let player = admitted.runtime_actor.ok_or("Citadel explorer")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        local(ROOM)
    );
    let boss = creature(owner, BOSS, PRINCESS).await?;
    for (command, location) in [(7440, pos(33928, 32761, -9)), (7441, pos(33930, 32761, -9))] {
        let bird = creature(owner, BIRD, location).await?;
        // Crystal's Furious Jaracal entry has no corpse or loot (lines 20–21, 68–69).
        super::questpc7_native_deaths_fixtures::lethal_creature_without_corpse(
            owner, admitted, bird, command, BIRD,
        )
        .await?;
    }
    suppress_reinforcement(owner, admitted).await?;
    let initial_health = {
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .live_creature_health(boss)
            .ok_or("living princess")?;
        let yellow = health * 31 / 100;
        let red = health * 30 / 100;
        for (ordinal, damage, expected) in [
            (1, health - yellow, yellow),
            (2, yellow - red, health),
            (2, yellow - red, health),
            (3, health, health),
        ] {
            let damage = i64::try_from(damage)?;
            runtime
                .borrow_exact_actor_commit_at(owner.owner_now().get() / 1000)
                .commit_swing_damage_for_bound_attacker(
                    boss,
                    player,
                    CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(7442).map_err(debug)?,
                    ),
                    ordinal,
                    OwnerDamageCommand {
                        target: BOSS.as_bytes(),
                        occurrence: admitted.game_session_id.as_bytes(),
                        binding: b"magnolia-first-life",
                        damage,
                    },
                )
                .map_err(debug)?;
            assert_eq!(runtime.live_creature_health(boss), Some(expected));
            assert_eq!(runtime.moonsnow_revival_due(boss), ordinal != 1);
        }
        assert_eq!(runtime.live_creature_health(boss), Some(52_000));
        assert!(runtime.moonsnow_revival_due(boss));
        health
    };
    assert!(initial_health > 0);
    assert_eq!(
        track().await?,
        17,
        "neither the revival nor a lethal hit before the burst can advance the quest"
    );
    owner.drain_quest_encounter_deadlines().await;
    assert!(!owner.runtime.lock().await.moonsnow_revival_due(boss));
    assert!(!owner.states.spell_states.lock().await.is_dead(player), "the player must survive Magnolia's ice strike");
    super::questpc7_native_deaths_fixtures::lethal_creature(owner, admitted, boss, 7443, BOSS)
        .await?;
    assert_eq!(track().await?, 18);
    owner.drain_quest_encounter_deadlines().await;

    travel(owner, admitted, TORCH_APPROACH).await?;
    assert_eq!(
        visible_use(owner, admitted, TORCH, 216, None).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 54610).await?, 1);
    travel(owner, admitted, ICICLES_APPROACH).await?;
    assert_eq!(
        visible_use(owner, admitted, ICICLES, 6966, None).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39578).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, 39578, WALL_APPROACH, WALL, 1).await?,
        UseDisposition::Rejected,
        "the cold wall withstands the icicle"
    );
    assert_eq!(
        interact_from(owner, admitted, 54610, WALL_APPROACH, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(track().await?, 19);
    assert_eq!(
        interact_from(owner, admitted, 39578, WALL_APPROACH, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(track().await?, 20);

    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "rope fence")?
        .ok_or("rope fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: SHAFT_APPROACH,
            item: "oteryn:item.tibia.i3003".into(),
            count: 1,
        },
        420,
        true,
    )
    .await?;
    travel(owner, admitted, SHAFT_APPROACH).await?;
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
        .ok_or("rope use clock")?;
    assert_eq!(
        visible_use(owner, admitted, SHAFT, 12935, Some(3003)).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        local(START)
    );
    assert_eq!(quantity(h, owner, 3003).await?, 1);

    travel(owner, admitted, NILAVARNA).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "moon").await?;
    assert_eq!(track().await?, 21);
    assert_eq!(quantity(h, owner, 54638).await?, 1);
    let completed: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL
         FROM game_character_quest_states WHERE quest_key=$1",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(completed);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind("oteryn:achievement/amati_s_echo")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, 1);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Shards of a Broken Moon",
        "A Danger Averted",
        true,
    )
    .await?;
    assert!(journal.contains("Skewered Fish"), "{journal}");
    Ok(())
}
