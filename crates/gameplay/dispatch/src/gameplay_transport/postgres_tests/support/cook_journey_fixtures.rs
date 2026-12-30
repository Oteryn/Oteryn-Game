use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
use super::fixture::{Harness, debug};
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::{native_journal_description_and_resume, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(super) const NAME: &str = "draccoon-cook-rescue";
pub(super) const BULLWRECK_VARIANT: &str = "bullwreck";
const QUEST: &str = "oteryn:quest.authored.20_years_a_cook_quest";
const CHEATY: &str = "oteryn:npc.cheaty";
const DRACCOON: &str = "oteryn:npc.the_draccoon_npc";
const RATHA: &str = "oteryn:creature.the_rest_of_ratha";
const FRYCLOPS: &str = "oteryn:creature.fryclops";
const STORY: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/story";
const ESSENCES: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/essences";
const HARP_AT: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/harp-at";
const BULLTAUR_SURVEY: &str =
    "oteryn:quest-progress/authored/20_years_a_cook_quest/bulltaur-survey";
const EMPTY: u32 = 44527;
const FILLED: u32 = 44528;
const AXE: u32 = 44525;

const fn position(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const START: Position = position(32844, 32138, -6);
const HIDEOUT_APPROACH: Position = position(32975, 32110, -7);
const HIDEOUT_ARRIVAL: Position = position(32973, 32088, -8);
const DRACCOON_CONTACT: Position = position(32972, 32078, -8);
const RATHA_ENTRANCE: Position = position(32592, 31936, -5);
const RATHA_ARRIVAL: Position = position(33391, 31453, -15);
const RATHA_EXIT_APPROACH: Position = position(33389, 31453, -15);
const RATHA_EXIT_ARRIVAL: Position = position(32592, 31938, -5);
const HARP: Position = position(33391, 31452, -15);
const DUST: Position = position(33392, 31452, -15);
const BOX: Position = position(33393, 31452, -15);
const VESSEL: Position = position(33386, 31454, -15);
const FRYCLOPS_APPROACH: Position = position(32246, 31833, -7);
const CATAPULT: Position = position(32348, 31595, -6);
const AXE_CRATE: Position = position(32346, 31601, -6);
const AXE_APPROACH: Position = position(32347, 31601, -6);
const ISLAND_ARRIVAL: Position = position(32353, 31597, -6);
const FRYCLOPS_SPAWN: Position = position(32354, 31597, -6);
const FRYCLOPS_BAIT: Position = position(32351, 31597, -6);
const ISLAND_RETURN_APPROACH: Position = position(32354, 31599, -6);
const BULLTAUR_APPROACH: Position = position(32800, 32365, -8);
const BULLTAUR_ENTRANCE: Position = position(32799, 32365, -8);
const BULLTAUR_ARRIVAL: Position = position(32874, 32373, -8);
const CONTROLLERS: [Position; 2] = [position(32923, 32314, -11), position(32924, 32314, -11)];
const CONTROLLER_APPROACH: Position = position(32923, 32315, -11);
const BROOD_APPROACH: Position = position(33187, 31191, -7);
const BROOD_ARRIVAL: Position = position(33216, 31125, -14);

fn tile(at: Position) -> TilePos {
    TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[
            HIDEOUT_APPROACH,
            HIDEOUT_ARRIVAL,
            DRACCOON_CONTACT,
            RATHA_ENTRANCE,
            RATHA_ARRIVAL,
            FRYCLOPS_APPROACH,
            CATAPULT,
            AXE_CRATE,
            ISLAND_ARRIVAL,
            BULLTAUR_APPROACH,
            BULLTAUR_ENTRANCE,
            BULLTAUR_ARRIVAL,
            CONTROLLER_APPROACH,
            BROOD_APPROACH,
            BROOD_ARRIVAL,
        ],
    )
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    to: StepDirection,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, to).await
}

fn ratha_ash(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<(u16, u64)> {
    use crate::map::view::{MapEntryKey, MapFacts, compose_tile, placement_key};

    let map = owner.bundle_map().ok_or("Cook source map")?;
    let at = tile(DUST);
    let key = placement_key(at, 1).ok_or("Ratha ash placement")?;
    let placement = MapEntryKey::Base(key);
    let current = compose_tile(&map.overlay, &map.facts, at)
        .map_err(debug)?
        .ok_or("Ratha ash tile")?;
    current
        .entries
        .iter()
        .find(|entry| entry.source.key() == placement)
        .map(|entry| (entry.facts.appearance_id, map.facts.object_revision(key)))
        .ok_or_else(|| "Ratha ash appearance".into())
}

async fn wait_for_ratha_ashes(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    previous: i64,
) -> TestResult {
    let shutdown = oteryn_foundation::CancellationToken::new();
    let wait = async {
        let result = tokio::time::timeout(std::time::Duration::from_secs(9), async {
            let mut poll = tokio::time::interval(std::time::Duration::from_millis(100));
            loop {
                if ratha_ash(owner)?.0 == 3134 {
                    match owner.root.read_quest_clock().await {
                        Ok(now) if now >= previous + 6 => return Ok(()),
                        Ok(_) => {}
                        Err(error) if error.is_holder_unavailable() => {}
                        Err(error) => return Err(Box::<dyn std::error::Error>::from(error)),
                    }
                }
                poll.tick().await;
            }
        })
        .await;
        shutdown.cancel();
        result?
    };
    // The in-process connection does not start the Channel's source timer owner.
    let ((), result) = tokio::join!(owner.run_source_owner_cycles(&shutdown), wait);
    result
}

async fn use_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    pos: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    let target = object_target(owner, tile(pos), ordinal)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &target).await
}

async fn apply_tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tool: u32,
    pos: Position,
) -> TestResult<UseDisposition> {
    let definition = owner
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
        .ok_or("specific Cook quest tool")?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Cook tool clock")?;
    let command = admitted.continuity.next_command_id;
    let target = object_target(owner, tile(pos), 1)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let response = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    decode_use_result(&response).map_err(debug)
}

async fn single_live_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    creature: &str,
) -> TestResult<crate::foundation::ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    let actors = runtime.current_live_creature_census().map_err(debug)?;
    let mut matching = actors
        .into_iter()
        .filter(|&actor| runtime.matches_live_creature_identity(actor, creature.as_bytes()));
    let actor = matching
        .next()
        .ok_or_else(|| format!("expected a live Cook quest creature {creature}"))?;
    assert!(matching.next().is_none());
    Ok(actor)
}

pub(super) async fn exercise_bullwreck(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("the published Cook quest")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(STORY.into(), 6)],
        174,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    use_bulltaur_controller(owner, admitted, h).await
}

async fn use_bulltaur_controller(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    arrive(owner, admitted, tile(BULLTAUR_APPROACH)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, BULLTAUR_ARRIVAL);
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, position(32875, 32373, -8));
    assert_eq!(stage(h, BULLTAUR_SURVEY).await?.unwrap_or_default(), 0);

    arrive(owner, admitted, tile(CONTROLLER_APPROACH)).await?;
    assert_eq!(
        use_world(owner, admitted, CONTROLLERS[0], 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, BULLTAUR_SURVEY).await?, Some(1));
    assert_eq!(stage(h, STORY).await?, Some(6));
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("controller use clock")?;
    assert_eq!(
        use_world(owner, admitted, CONTROLLERS[1], 1).await?,
        UseDisposition::Rejected
    );
    assert_eq!(stage(h, BULLTAUR_SURVEY).await?, Some(1));
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "20 Years a Cook Quest",
        "Bullwreck",
        true,
    )
    .await?;
    assert!(journal.contains("bonelord necropolis"), "{journal}");

    arrive(owner, admitted, tile(BULLTAUR_ARRIVAL)).await?;
    walk(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, BULLTAUR_APPROACH);
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("Cook native content")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let placements = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [cheaty, draccoon] =
        install_published(owner, admitted, [CHEATY, DRACCOON], &placements).await?;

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
        .ok_or("Cook capabilities")?;
    for capability in required {
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        );
    }

    arrive(owner, admitted, tile(HIDEOUT_APPROACH)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, HIDEOUT_APPROACH);
    arrive(owner, admitted, tile(START)).await?;
    talk(owner, admitted, cheaty, 200, "hi").await?;
    talk(owner, admitted, cheaty, 201, "talk").await?;
    talk(owner, admitted, cheaty, 202, "yes").await?;
    assert_eq!(stage(h, STORY).await?, Some(1));
    talk_expecting(
        owner,
        admitted,
        cheaty,
        203,
        "talk",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let assignment_receipts: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE transition_key='oteryn:quest-reward/authored-cook/accept'),
                count(*) FILTER (WHERE completes)
         FROM game_character_quest_receipts WHERE quest_key=$1",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(assignment_receipts, (1, 0));
    arrive(owner, admitted, tile(HIDEOUT_APPROACH)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, HIDEOUT_ARRIVAL);
    arrive(owner, admitted, tile(DRACCOON_CONTACT)).await?;
    talk(owner, admitted, draccoon, 300, "hi").await?;
    talk(owner, admitted, draccoon, 301, "mission").await?;
    assert_eq!(stage(h, STORY).await?, Some(2));

    arrive(owner, admitted, tile(RATHA_ENTRANCE)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, RATHA_ARRIVAL);
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(stage(h, STORY).await?, Some(3));
    let survey_ratha = single_live_creature(owner, RATHA).await?;
    arrive(owner, admitted, tile(RATHA_EXIT_APPROACH)).await?;
    walk(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, RATHA_EXIT_ARRIVAL);
    assert!(
        !owner
            .runtime
            .lock()
            .await
            .contains_live_creature(survey_ratha)
    );
    arrive(owner, admitted, tile(DRACCOON_CONTACT)).await?;
    talk(owner, admitted, draccoon, 400, "hi").await?;
    talk(owner, admitted, draccoon, 401, "mission").await?;
    assert_eq!(stage(h, STORY).await?, Some(4));

    arrive(owner, admitted, tile(RATHA_ENTRANCE)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, RATHA_ARRIVAL);
    walk(owner, admitted, StepDirection::East).await?;
    let ratha = single_live_creature(owner, RATHA).await?;
    assert_ne!(ratha, survey_ratha);
    let extract_start = position(33392, 31453, -15);
    arrive(owner, admitted, tile(extract_start)).await?;
    assert_eq!(
        use_world(owner, admitted, BOX, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, EMPTY).await?, 1);
    assert_eq!(
        apply_tool(owner, admitted, EMPTY, DUST).await?,
        UseDisposition::Rejected
    );

    for total in 1..=3 {
        if total > 1 {
            let previous = stage(h, HARP_AT).await?.ok_or("previous harp cue")?;
            wait_for_ratha_ashes(owner, previous).await?;
            assert_eq!(single_live_creature(owner, RATHA).await?, ratha);
        }
        arrive(owner, admitted, tile(extract_start)).await?;
        assert_eq!(
            apply_tool(owner, admitted, EMPTY, HARP).await?,
            UseDisposition::Committed,
            "Harp cue for essence {total}",
        );
        let dust = ratha_ash(owner)?;
        assert_eq!(dust.0, 44598);
        assert_eq!(
            apply_tool(owner, admitted, EMPTY, DUST).await?,
            UseDisposition::Committed
        );
        assert_eq!(carried(h, EMPTY).await?, 0);
        assert_eq!(carried(h, FILLED).await?, 1);
        assert_eq!(
            ratha_ash(owner)?,
            dust,
            "filling the container preserves the ash timer"
        );
        arrive(owner, admitted, tile(position(33387, 31454, -15))).await?;
        assert_eq!(
            apply_tool(owner, admitted, FILLED, VESSEL).await?,
            UseDisposition::Committed
        );
        assert_eq!(stage(h, ESSENCES).await?, Some(total));
        assert_eq!(carried(h, EMPTY).await?, 1);
        assert_eq!(carried(h, FILLED).await?, 0);
    }
    assert!(
        owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(ratha, RATHA.as_bytes()),
        "collecting an essence must not kill Ratha"
    );

    arrive(owner, admitted, tile(RATHA_EXIT_APPROACH)).await?;
    walk(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, RATHA_EXIT_ARRIVAL);
    arrive(owner, admitted, tile(DRACCOON_CONTACT)).await?;
    talk(owner, admitted, draccoon, 500, "hi").await?;
    talk(owner, admitted, draccoon, 501, "mission").await?;
    assert_eq!(stage(h, STORY).await?, Some(5));
    arrive(owner, admitted, tile(FRYCLOPS_APPROACH)).await?;
    walk(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, ISLAND_ARRIVAL);
    let rival = single_live_creature(owner, FRYCLOPS).await?;
    {
        let runtime = owner.runtime.lock().await;
        let rival_at = runtime
            .read_actor_position(rival)
            .map_err(debug)?
            .position();
        assert_eq!(
            (rival_at.x, rival_at.y, rival_at.floor),
            (
                i32::from(FRYCLOPS_SPAWN.x),
                i32::from(FRYCLOPS_SPAWN.y),
                FRYCLOPS_SPAWN.floor.unsigned_abs().into()
            ),
        );
    }
    arrive(owner, admitted, tile(AXE_APPROACH)).await?;
    assert_eq!(
        use_world(owner, admitted, AXE_CRATE, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, AXE).await?, 1);
    arrive(owner, admitted, tile(position(32348, 31594, -6))).await?;
    assert_eq!(
        apply_tool(owner, admitted, AXE, CATAPULT).await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(h, AXE).await?, 1);
    assert_eq!(stage(h, STORY).await?, Some(5));
    arrive(owner, admitted, tile(FRYCLOPS_BAIT)).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(10))
        .ok_or("Fryclops arrival grace")?;
    // Fryclops burns for up to 240 health a hit: the bait needs health that survives the lure.
    // A level refresh the story still owes installs the own health again, so every second sets it.
    let actor = admitted.runtime_actor.ok_or("Cook actor")?;
    assert!(
        !owner.states.spell_states.lock().await.is_dead(actor),
        "the player reaches the basket alive"
    );
    let own_health = bait_health(owner, admitted, (20_000, 20_000)).await?;
    let mut reached_basket = false;
    for _ in 0..8 {
        bait_health(owner, admitted, (20_000, 20_000)).await?;
        monster_second(owner).await;
        let rival_at = owner
            .runtime
            .lock()
            .await
            .read_actor_position(rival)
            .map_err(debug)?
            .position();
        if (32351..=32353).contains(&rival_at.x) && (31596..=31598).contains(&rival_at.y) {
            reached_basket = true;
            break;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(1))
            .ok_or("Fryclops pursuit clock")?;
    }
    assert!(
        reached_basket,
        "the live rival follows the player into the basket"
    );
    assert!(
        !owner.states.spell_states.lock().await.is_dead(actor),
        "the bait survives the lure"
    );
    bait_health(owner, admitted, own_health).await?;
    arrive(owner, admitted, tile(position(32348, 31594, -6))).await?;
    assert_eq!(
        apply_tool(owner, admitted, AXE, CATAPULT).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, STORY).await?, Some(6));
    assert_eq!(carried(h, AXE).await?, 0);
    assert!(
        !owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(rival, FRYCLOPS.as_bytes())
    );
    arrive(owner, admitted, tile(ISLAND_RETURN_APPROACH)).await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, position(32247, 31833, -7));

    arrive(owner, admitted, tile(BROOD_APPROACH)).await?;
    walk(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, BROOD_APPROACH);
    use_bulltaur_controller(owner, admitted, h).await?;
    arrive(owner, admitted, tile(DRACCOON_CONTACT)).await?;
    talk(owner, admitted, draccoon, 600, "hi").await?;
    assert!(
        talk(owner, admitted, draccoon, 601, "mission")
            .await?
            .iter()
            .any(|line| line.contains("herald"))
    );
    assert_eq!(stage(h, STORY).await?, Some(7));
    talk_expecting(
        owner,
        admitted,
        draccoon,
        602,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key = 'oteryn:outfit.draccoon_herald/quest-grant/0'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "20 Years a Cook Quest",
        "The Draccoon’s assignment",
        true,
    )
    .await?;
    assert!(journal.contains("Nimmersatt"), "{journal}");
    arrive(owner, admitted, tile(BROOD_APPROACH)).await?;
    walk(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, BROOD_ARRIVAL);
    Ok(())
}

/// Gives the bait this health and maximum and answers what it had before.
async fn bait_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    (health, maximum): (u32, u32),
) -> TestResult<(u32, u32)> {
    let actor = admitted.runtime_actor.ok_or("Cook actor")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, admitted.game_session_id)
        .ok_or("Cook state")?;
    let before = (state.health, state.facts.max_health);
    state.facts.max_health = maximum;
    state.health = health;
    Ok(before)
}

/// The monster turns of one second. The Channel asks several times a second: a turn that finds
/// the spell states taken or first reads its facts is asked again before the clock goes on.
async fn monster_second(owner: &ComposedFreshAdmission<'_, '_, '_>) {
    let before = owner.states.spell_states.lock().await.monster_ai_sequence;
    for turn in 1..=20 {
        Box::pin(owner.drain_monster_melee()).await;
        if turn >= 3 && owner.states.spell_states.lock().await.monster_ai_sequence > before {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}
