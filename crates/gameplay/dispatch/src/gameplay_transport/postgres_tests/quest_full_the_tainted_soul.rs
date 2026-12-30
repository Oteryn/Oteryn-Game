//! Slice through the first attempt to free a soul. Ekatrix credit is checked separately
//! against the native death rule. No quest progress or boss access is seeded.
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::{input_item, local, npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU64;
use std::time::Instant;

const NAME: &str = "tainted_soul_first_release";
const QUEST: &str = "oteryn:quest.the_tainted_soul";
const SOUL: &str = "oteryn:creature.tainted_soul";
// Crystal 201189f8 actions_star_herb.lua:1-19 and actions_holy_water.lua:41-55,141.
// Fandom The Tainted Souls Quest/Spoiler, "Obtaining the Items".
const HERB: u32 = 3736;
const ANTLERS: u32 = 10297;
const WATER: u32 = 133;
const TALISMAN: u32 = 22008;
const SACRED: u32 = 22009;

#[test]
fn ekatrix_credit_requires_all_releases_and_cannot_repeat() -> TestResult {
    use oteryn_gameplay_quests::quest::{loader, source_deaths};
    use std::collections::BTreeMap;

    let state = loader::load_embedded_quest_state("tainted-soul-credit").map_err(debug)?;
    let catalogue = state.catalogue();
    let rule = source_deaths::rules()?
        .iter()
        .find(|r| r.quest == QUEST && r.matches_creature("oteryn:creature.ekatrix"))
        .ok_or("Ekatrix death credit")?;
    let transition = catalogue
        .transition(&rule.transition)
        .ok_or("Ekatrix transition")?;
    assert!(rule.requires_damage && transition.completes);
    let souls = catalogue
        .track("oteryn:quest-progress/chosen-source/the_tainted_soul/s3")
        .ok_or("release count")?;
    let mut tracks = BTreeMap::from([(souls.key.clone(), souls.max - 1)]);
    assert!(!rule.active(&tracks));
    tracks.insert(souls.key.clone(), souls.max);
    assert!(rule.active(&tracks));
    for change in catalogue.evaluate(transition, &tracks, 0).map_err(debug)? {
        tracks.insert(change.track, change.after);
    }
    assert_eq!(tracks[&souls.key], souls.max);
    for stage in ["s4", "s5"] {
        let key = format!("oteryn:quest-progress/chosen-source/the_tainted_soul/{stage}");
        assert_eq!(tracks.get(&key), Some(&1));
    }
    assert!(!rule.active(&tracks));
    Ok(())
}

fn cave_spawn() -> TestResult<Position> {
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-18000-19999.json"
    )))?;
    let point = source["records"]
        .as_array()
        .ok_or("spawn records")?
        .iter()
        .filter_map(|r| r["declaration"]["points"].as_array())
        .flatten()
        .find(|p| p["creature"] == SOUL)
        .ok_or("Tainted Soul spawn")?;
    let mut cell: Position = serde_json::from_value(point["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

#[test]
fn tainted_soul_first_release() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            npc_scenario(cave_spawn()?, |owner, admitted, h| {
                Box::pin(exercise(owner, admitted, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn inventory(h: &Harness, expected: [i64; 5]) -> TestResult {
    for (item, count) in [HERB, ANTLERS, WATER, TALISMAN, SACRED]
        .into_iter()
        .zip(expected)
    {
        assert_eq!(carried(h, item).await?, count, "carried item {item}");
    }
    Ok(())
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use UseDisposition::{Committed, NothingToUse};
    let position = cave_spawn()?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("current player")?;
    // Prepare external loot/purchases, including a spare flask for replay.
    for (i, item) in [HERB, ANTLERS, WATER, WATER].into_iter().enumerate() {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            80 + u64::try_from(i)?,
            true,
        )
        .await?;
    }
    inventory(h, [1, 1, 2, 0, 0]).await?;
    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[4, 6, 11, 15, 18])?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let reference = |item| {
        index
            .definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
            .ok_or("item definition")
    };
    // exchange_carried resolves both handles afresh from each inventory snapshot.
    let mut intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("target")?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(debug)?;
    for (source, target, expected, counts) in [
        (WATER, ANTLERS, NothingToUse, [1, 1, 2, 0, 0]),
        (HERB, ANTLERS, Committed, [0, 0, 2, 1, 0]),
        (WATER, TALISMAN, Committed, [0, 0, 1, 0, 1]),
        (WATER, SACRED, NothingToUse, [0, 0, 1, 0, 1]),
    ] {
        let (next, outcome, _) = super::item_craft_fixtures::exchange_carried(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(reference(source)?),
            Some(reference(target)?),
        )
        .await?;
        *admitted = next;
        assert_eq!(outcome, expected, "{source} on {target}");
        inventory(h, counts).await?;
    }

    // Stage a live native target beside the player, with its catalogue health.
    let entity = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let health = runtime
            .companion_policy(SOUL)
            .map_err(debug)?
            .maximum_health;
        runtime
            .commit_quest_creature_spawn(&[(SOUL, health, local(position))])
            .map_err(debug)?;
        let soul = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|c| runtime.matches_live_creature_identity(c.actor, SOUL.as_bytes()))
            .ok_or("live Tainted Soul")?;
        EntityRef {
            identity: soul.actor.placement_identity(),
            generation: soul.generation,
        }
    };
    intent.use_with_map_item = None;
    intent.use_with = Some(entity);
    let (next, outcome, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &encode_item_use_intent(&intent).map_err(debug)?,
        Some(reference(SACRED)?),
    )
    .await?;
    *admitted = next;
    // Current boundary. Replace this refusal with release credit when s3 is wired.
    assert_eq!(outcome, UseDisposition::Rejected);
    inventory(h, [0, 0, 1, 0, 1]).await?;
    let progressed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_quest_tracks
         WHERE character_id = encode($1,'hex')::uuid AND quest_key = $2)",
    )
    .bind(super::fixture::id(41).as_slice())
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(!progressed, "refused USE wrote quest progress");
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .iter()
            .any(|c| {
                c.actor.placement_identity() == entity.identity && c.generation == entity.generation
            }),
        "refused USE removed the soul"
    );
    eprintln!("Verified both talismans, wrong order, replay and first soul USE: {outcome:?}");
    Ok(())
}
