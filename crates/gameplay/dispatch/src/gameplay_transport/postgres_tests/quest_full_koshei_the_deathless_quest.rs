//! Fandom Koshei the Deathless Quest/Spoiler, including the successful sundial
//! before the upper box. Prepare a Premium Monk, wallet, supplies and travel.
//! As in the original journey, age the paid order through a fenced transition.
use super::classic_quest_native_fixtures::{use_object, walkable};
use super::fixture::{Harness, debug, id};
use super::m01b_explore_fixtures::koshei::{POINTS, TRACK, relocate, step};
use super::quest_world_callbacks_fixtures::input_item;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

use super::Dependencies;
use super::koshei_the_deathless_journey_fixtures::{STAGING, TOMB_STATUE, world};
use super::m01b_explore_fixtures::koshei::QUEST;
use crate::foundation::ChannelContentPin;
use oteryn_gameplay_quests::quest::{koshei_amulet, world_callbacks};
use serde_json::Value;
use std::time::Instant;

#[test]
fn koshei_catacombs_and_rewards() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED koshei_catacombs_and_rewards duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(admin: String) -> TestResult {
    super::reset();
    let start = STAGING;
    let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
    let (controller, baseline) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = controller.active().ok_or("active World generation")?;
    let world = world(active.native_gameplay().ok_or("native gameplay")?)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let frame = world.frame_binding_digest(world_id);
    let cells = world
        .movement_cells(baseline.qualified_room().movement_cells())
        .map_err(debug)?;
    let world_room = baseline
        .qualified_room()
        .bundle_view(
            cells,
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("published World room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin.clone(),
        world_room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    // As in the shared Koshei crop, this room has no native onDeath task.
    deps.runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    let h = Harness::create_quest_reward(admin, "koshei_route", true).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;

    let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&world_room), Some(&world_room));
    let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    // The final claim set can retain the exact prior hash even when the
    // intermediate authored binding includes a corrected reply.
    let prior = [
        197, 201, 252, 19, 75, 150, 184, 183, 67, 137, 230, 212, 189, 89, 92, 39, 61, 138, 224,
        141, 185, 178, 137, 117, 141, 14, 198, 90, 153, 80, 214, 190,
    ];
    assert!(
        catalogue.catalogue().definition_hash(QUEST) == Some(prior)
            || oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                catalogue.catalogue(),
                QUEST,
                &prior
            )
            .is_some()
    );
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));

    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&catalogue)?;
    let index = journal
        .content
        .active()
        .quests()
        .iter()
        .position(|q| q.key == QUEST);
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &pin,
        &pin,
        world.map_revision(),
    )
    .await?;
    let mut admitted = deps.admitted;

    super::srx3_activity_source_fixture::prepare_player_vocation(
        &h,
        &owner,
        &mut admitted,
        1900,
        "monk",
    )
    .await?;
    // Mint through the same starter owner as the native journey. A manually
    // inserted backpack occupies the slot without recording the starter grant.
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    let native = active.native_gameplay().ok_or("native items")?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &admitted.item_fence.ok_or("starter fence")?,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    eprintln!("POSTGRES_DATABASE_READY koshei_catacombs_and_rewards");
    let result = play(&mut owner, &mut admitted, &h, &world, index).await;
    drop(owner);
    drop(authority);
    drop(seal);
    result.and(h.cleanup().await)
}

fn cyclops() -> TestResult<Position> {
    let doc: Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let cell = &doc["records"]
        .as_array()
        .ok_or("NPCs")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == CYCLOPS)
        .ok_or("Cyclops")?["cell"];
    Ok(at(
        serde_json::from_value(cell["x"].clone())?,
        serde_json::from_value(cell["y"].clone())?,
        -serde_json::from_value::<i8>(cell["floor"].clone())?,
    ))
}

fn chests() -> TestResult<[Position; 7]> {
    let rows: Value = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/reward-claims-00100-00199.json"
    ))?;
    let mut result = Vec::new();
    for suffix in [
        "amulet_part1",
        "amulet_part2",
        "amulet_part3",
        "amulet_part4",
        "the_deathless_gold",
        "the_deathless_legs",
        "the_deathless_platinum",
    ] {
        let key = format!("koshei_the_deathless.koshei_{suffix}");
        let p = &rows["records"]
            .as_array()
            .ok_or("claims")?
            .iter()
            .map(|r| &r["definition"])
            .find(|r| {
                r["identity"]["key"]
                    .as_str()
                    .is_some_and(|k| k.ends_with(&key))
            })
            .ok_or(key)?["placements"][0]["source_binding"]["project_position"];
        result.push(at(
            serde_json::from_value(p["x"].clone())?,
            serde_json::from_value(p["y"].clone())?,
            -serde_json::from_value::<i8>(p["z"].clone())?,
        ));
    }
    result.try_into().map_err(|_| "seven chests".into())
}

fn doors() -> TestResult<(Position, Position)> {
    let movement: Value = serde_json::from_str(include_str!(
        "../../../../../../content/movement/source-bindings.json"
    ))?;
    let (x, y, z, _): (u16, u16, i8, u16) = serde_json::from_value(movement["gate"].clone())?;
    let bindings: Value = serde_json::from_str(include_str!(
        "../../../../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    ))?;
    let door = bindings["bindings"]
        .as_array()
        .ok_or("doors")?
        .iter()
        .find(|r| r["track"] == SEALED)
        .ok_or("reward door")?;
    let (a, b, c): (u16, u16, i8) = serde_json::from_value(door["position"].clone())?;
    Ok((at(x, y, z), at(a, b, -c)))
}

const FORGE: &str = "oteryn:quest-progress/qnpcfx/koshei/amulet";
const FORGE_STARTED_AT: &str = "oteryn:quest-progress/qnpcfx/koshei/amulet_started_at";
const AGE_FORGE: &str = "oteryn:quest-transition/koshei/fixture-age-forge-order";
const ENTERED: &str = "oteryn:quest-progress/koshei/tomb-entered";
const KILLED: &str = "oteryn:quest-progress/koshei/tomb-defeated";
const SEALED: &str = "oteryn:quest-progress/quest/u8_1/koshei_the_deathless/reward_door";
const CREATURE: &str = "oteryn:creature.koshei_the_deathless";
const CYCLOPS: &str = "oteryn:npc.a_sweaty_cyclops";
const FORGE_COLLECT: &str = "oteryn:quest-reward/qnpcfx-koshei-collect";
const ITEMS: [i32; 7] = [7530, 7528, 7531, 7529, 7532, 645, 3035];

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}
#[derive(Debug, Default, PartialEq, Eq)]
struct State {
    mission: [i64; 5],
    items: [i64; ITEMS.len()],
    gold: i64,
    completed: bool,
}
impl State {
    async fn read(h: &Harness) -> TestResult<Self> {
        let mission = sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT coalesce(max(value) FILTER(WHERE track_key=$1),0), \
             coalesce(max(value) FILTER(WHERE track_key=$2),0), \
             coalesce(max(value) FILTER(WHERE track_key=$3),0), \
             coalesce(max(value) FILTER(WHERE track_key=$4),0), \
             greatest(max(value) FILTER(WHERE track_key=$5),0) \
             FROM game_character_quest_tracks WHERE character_id=encode($6,'hex')::uuid",
        )
        .bind(TRACK)
        .bind(FORGE)
        .bind(ENTERED)
        .bind(KILLED)
        .bind(SEALED)
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        let mut items = [0; ITEMS.len()];
        for (index, item) in ITEMS.iter().enumerate() {
            items[index] = sqlx::query_scalar(
                "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances \
                 WHERE lifecycle=1 AND definition_production_key=$1",
            )
            .bind(format!("oteryn:item.tibia.i{item}"))
            .fetch_one(&h.pool)
            .await?;
        }
        let gold = sqlx::query_scalar(
            "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
               AND i.definition_production_key='oteryn:item.tibia.i3031'",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        let completed = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE \
             character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completed_character_revision IS NOT NULL)",
        ).bind(id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
        Ok(Self {
            mission: [mission.0, mission.1, mission.2, mission.3, mission.4],
            items,
            gold,
            completed,
        })
    }
}

async fn move_to(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    p: Position,
) -> TestResult {
    relocate(
        owner,
        admitted.runtime_actor.ok_or("player")?,
        admitted.game_session_id,
        p,
    )
    .await
}

async fn commission(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    expected: &mut State,
) -> TestResult {
    use oteryn_gameplay_quests::quest::reward_callbacks;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    let callbacks =
        reward_callbacks::load_for(owner.quest_catalogue.as_deref().ok_or("quest catalogue")?)?;
    let start = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-reward/qnpcfx-koshei-start")
        .ok_or("forge start")?;
    let collect = callbacks
        .iter()
        .find(|c| c.key == FORGE_COLLECT)
        .ok_or("forge collect")?;
    let npc = cyclops()?;
    move_to(owner, admitted, at(npc.x + 1, npc.y, npc.floor)).await?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [CYCLOPS], [npc])
            .await?;
    let (paid, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, start, false).await?;
    assert_eq!(paid, NpcIntentDisposition::Ok);
    expected.items = [0; ITEMS.len()];
    expected.mission[1] = 1;
    assert_eq!(State::read(h).await?, *expected);
    let (early, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, collect, false).await?;
    assert_eq!(early, NpcIntentDisposition::Rejected);
    assert_eq!(State::read(h).await?, *expected);
    // Model the donor's 24-hour wait through a new quest revision. The reward
    // and its deferred SQL guard both continue to use PostgreSQL time.
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("forge timing fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let outcome = slot
        .commit_quest_transition_with_admission(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            crate::durability::quest_state::QuestTransitionRequest {
                transition_key: AGE_FORGE.into(),
                cause: crate::durability::quest_state::QuestCause::Command(
                    crate::foundation::CommandRef::new(
                        admitted.game_session_id,
                        crate::foundation::CommandId::new(51_001).map_err(debug)?,
                    ),
                ),
            },
            std::sync::Arc::clone(owner.quest_catalogue.as_ref().ok_or("quest catalogue")?),
            &owner.premium_coordinator,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(
        outcome,
        crate::durability::quest_state::QuestTransitionOutcome::Committed(_)
    ));
    drop(slot);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let (granted, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, collect, false).await?;
    assert_eq!(granted, NpcIntentDisposition::Ok);
    expected.items[4] = 1;
    expected.mission[1] = 2;
    assert_eq!(State::read(h).await?, *expected);
    Ok(())
}

async fn seal(
    expired: [u8; 16],
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::pressure_plate_sewer_fixtures::{VisibleMapUse, use_visible_map_target};
    let body = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .find(|corpse| {
            corpse.item.item_instance_id != expired
                && corpse.item.production_key == "oteryn:item.tibia.i7535"
        })
        .ok_or("the committed encounter kill must produce the fresh Koshei corpse")?;
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let amulet = index
        .definition_ref("Item", "oteryn:item.tibia.i7532", "definition-r1")
        .ok_or("amulet definition ref")?;
    let command = admitted.continuity.next_command_id;
    let (result, _) = use_visible_map_target(
        owner,
        admitted,
        command,
        VisibleMapUse {
            position: crate::map::overlay::TilePos {
                x: u16::try_from(body.position.x)?,
                y: u16::try_from(body.position.y)?,
                floor: i8::try_from(-body.position.floor)?,
            },
            appearance: 7535,
            require_handle: true,
            tool: Some(amulet),
        },
    )
    .await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    Ok(())
}

async fn puzzle(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<Position> {
    let callbacks =
        world_callbacks::load_for(owner.quest_catalogue.as_deref().ok_or("catalogue")?)?;
    let dial = callbacks
        .iter()
        .find(|c| c.key == koshei_amulet::SUNDIAL)
        .ok_or("dial")?;
    let native = dial.selector.native.as_ref().ok_or("dial placement")?;
    let p = native.position;
    let stand = at(p.x - 1, p.y, p.floor);
    move_to(owner, admitted, stand).await?;
    assert_ne!(
        use_object(owner, admitted, p, native.ordinal).await?,
        UseDisposition::Committed
    );
    // All five start at 2063. Turn the three that must be dark.
    let mut changed = 0;
    for requirement in &dial.world_requirements {
        let Some(statue) = callbacks
            .iter()
            .filter(|c| c.quest == QUEST && c.reversible)
            .filter_map(|c| c.selector.native.as_ref())
            .find(|n| n.position == requirement.position)
        else {
            continue;
        };
        if statue.appearance == requirement.appearance {
            continue;
        }
        let pos = statue.position;
        let near = [
            at(pos.x - 1, pos.y, pos.floor),
            at(pos.x + 1, pos.y, pos.floor),
            at(pos.x, pos.y + 1, pos.floor),
            at(pos.x, pos.y - 1, pos.floor),
        ]
        .into_iter()
        .find(|p| walkable(owner, *p))
        .ok_or("statue approach")?;
        move_to(owner, admitted, near).await?;
        assert_eq!(
            use_object(owner, admitted, pos, statue.ordinal).await?,
            UseDisposition::Committed,
            "statue {pos:?}"
        );
        changed += 1;
    }
    assert_eq!(changed, 3);
    move_to(owner, admitted, stand).await?;
    assert_eq!(
        use_object(owner, admitted, p, native.ordinal).await?,
        UseDisposition::Committed,
        "solved sundial"
    );
    assert_ne!(
        use_object(owner, admitted, p, native.ordinal).await?,
        UseDisposition::Committed
    );
    // Descend the revealed staircase with a real STEP while the coffin is open.
    let [passage] = dial.passages.as_slice() else {
        return Err("one coffin".into());
    };
    let c = passage.position;
    let (approach, direction) = [
        (at(c.x - 1, c.y, c.floor), StepDirection::East),
        (at(c.x + 1, c.y, c.floor), StepDirection::West),
        (at(c.x, c.y + 1, c.floor), StepDirection::North),
        (at(c.x, c.y - 1, c.floor), StepDirection::South),
    ]
    .into_iter()
    .find(|(p, _)| walkable(owner, *p))
    .ok_or("coffin approach")?;
    move_to(owner, admitted, approach).await?;
    step(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        direction,
    )
    .await?;
    let landed =
        super::full_world_support::position(owner, admitted.runtime_actor.ok_or("player")?).await?;
    assert_eq!(landed.floor, 1 - i16::from(c.floor), "coffin stairs");
    Ok(stand)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    world: &crate::map::boot::BundleWorld,
    journal_index: Option<usize>,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
    };
    use oteryn_protocol_oteryn::attack::ChaseMode;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.extend([3, 4, 6, 11, 13, 15, 16, 17, 18, 25]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("journey capabilities")?;
    let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    owner.quest_catalogue = Some(std::sync::Arc::new(
        catalogue
            .with_fixture_transition(QuestTransition {
                world_change: None,
                key: AGE_FORGE.into(),
                quest: QUEST.into(),
                effects: vec![QuestEffect {
                    track: FORGE_STARTED_AT.into(),
                    from: QuestComparison::Ge(1),
                    effect: QuestEffectKind::Set(now - 86_400),
                }],
                completes: false,
                experience: None,
            })
            .map_err(debug)?,
    ));
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let mut expected = State::default();
    assert_eq!(State::read(h).await?, expected);
    super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index).await?;

    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("forge fence")?;
    // Arrange the initial wallet, with no quest item, on the new test character.
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: cyclops()?,
            item: "oteryn:item.tibia.i3035".into(),
            count: 50,
        },
        51000,
        true,
    )
    .await?;
    expected.items[6] = 50;
    assert_eq!(State::read(h).await?, expected);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("combat fence")?;
    let build = owner
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    super::annihilator_combat::prepare_supplies(owner, admitted, &build, false).await?;

    let [mouth, hanger, nose, eye, gold, legs, platinum] = chests()?;
    let fragment_chests = [(mouth, 0), (hanger, 1), (nose, 0), (eye, 1)];
    for (index, ((x, y, floor, direction), (position, ordinal))) in
        POINTS.into_iter().zip(fragment_chests).enumerate()
    {
        let start = if direction == StepDirection::West {
            x + 1
        } else {
            x - 1
        };
        move_to(owner, admitted, at(start, y, floor)).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
        expected.mission[0] += 1;
        assert_eq!(State::read(h).await?, expected);
        assert_eq!(
            use_object(owner, admitted, position, ordinal).await?,
            UseDisposition::Committed
        );
        expected.items[index] = 1;
        assert_eq!(State::read(h).await?, expected);
        super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index)
            .await?;
    }

    {
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native")?;
        let mut runtime = owner.runtime.lock().await;
        // The spawn policy below reads the installed companion policies.
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let sources = world
            .activation_spawns(|key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            })
            .ok_or("source Koshei spawn policy")?;
        assert_eq!(
            runtime
                .begin_activation_spawn_sources(sources)
                .map_err(debug)?,
            1
        );
        let progress = runtime.realize_activation_spawn_window(0).map_err(debug)?;
        assert_eq!((progress.realized, progress.remaining), (1, 0));
        assert!(matches!(
            runtime.spawn_point_creatures().as_slice(),
            [(_, _, None)]
        ));
    }
    move_to(owner, admitted, STAGING).await?;
    assert_ne!(
        use_object(owner, admitted, TOMB_STATUE, 1).await?,
        UseDisposition::Committed
    );
    assert!(matches!(
        owner
            .runtime
            .lock()
            .await
            .spawn_point_creatures()
            .as_slice(),
        [(_, _, None)]
    ));
    assert_eq!(State::read(h).await?, expected);
    commission(owner, admitted, h, &mut expected).await?;
    super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index).await?;

    let stand = puzzle(owner, admitted).await?;
    assert_eq!(State::read(h).await?, expected);
    move_to(owner, admitted, at(gold.x - 1, gold.y, gold.floor)).await?;
    assert_eq!(
        use_object(owner, admitted, gold, 1).await?,
        UseDisposition::Committed
    );
    expected.gold = 100;
    assert_eq!(State::read(h).await?, expected);
    let (level_door, door_position) = doors()?;
    move_to(
        owner,
        admitted,
        at(level_door.x, level_door.y + 1, level_door.floor),
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, level_door, 1).await?,
        UseDisposition::Committed
    );
    move_to(
        owner,
        admitted,
        at(door_position.x + 1, door_position.y, door_position.floor),
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, door_position, 1).await?,
        UseDisposition::Locked
    );
    assert_eq!(State::read(h).await?, expected);

    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let potion_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Koshei potion fence")?;
    // Seed full stacks so the fixture covers the native fight's healing demand
    // when unrelated content changes combat rolls.
    for occurrence in [175, 176] {
        input_item(
            owner,
            potion_fence.item_fence(),
            &Offering {
                position: stand,
                item: super::annihilator_combat::PALADIN_POTION.into(),
                count: 100,
            },
            occurrence,
            true,
        )
        .await?;
    }

    move_to(owner, admitted, STAGING).await?;
    assert_eq!(
        use_object(owner, admitted, TOMB_STATUE, 1).await?,
        UseDisposition::Committed
    );
    expected.mission[2] = 1;
    let session = admitted.game_session_id;
    assert_eq!(State::read(h).await?, expected);
    let first = owner.runtime.lock().await.spawn_point_creatures()[0]
        .2
        .ok_or("first visit")?;
    let entry = super::koshei_the_deathless_journey_fixtures::callback()?;
    let room = entry.effects.encounter.as_ref().ok_or("tomb room")?;
    let [min, max] = room.areas().next().ok_or("tomb bounds")?;
    let edge = (min.x..=max.x)
        .find(|&x| {
            walkable(owner, at(x, max.y, max.floor)) && walkable(owner, at(x, max.y + 1, max.floor))
        })
        .ok_or("walkable southern tomb exit")?;
    move_to(owner, admitted, at(edge, max.y, max.floor)).await?;
    let leaving = admitted.continuity.next_command_id;
    step(owner, admitted, leaving, StepDirection::South).await?;
    step(owner, admitted, leaving, StepDirection::South).await?;
    {
        let runtime = owner.runtime.lock().await;
        assert!(!runtime.contains_live_creature(first));
        assert!(runtime.spawn_point_creatures()[0].2.is_none());
    }
    assert_eq!(State::read(h).await?, expected);
    move_to(owner, admitted, STAGING).await?;
    assert_eq!(
        use_object(owner, admitted, TOMB_STATUE, 1).await?,
        UseDisposition::Committed
    );
    let boss = {
        let runtime = owner.runtime.lock().await;
        let native_boss = runtime.spawn_point_creatures()[0]
            .2
            .ok_or("unoccupied native point")?;
        assert_ne!(native_boss, first);
        let visible = runtime.visible_entities();
        let mut matching = visible.creatures.into_iter().filter(|creature| {
            runtime.matches_live_creature_identity(creature.actor, CREATURE.as_bytes())
        });
        let boss = matching.next().ok_or(CREATURE)?;
        assert_eq!(
            boss.actor, native_boss,
            "entry must use the live native boss"
        );
        assert!(matching.next().is_none(), "entry must keep one live boss");
        boss
    };
    super::elvenbane_combat_fixtures::fight_until_lethal(
        owner,
        admitted,
        boss.actor,
        boss.generation,
        super::annihilator_combat::PALADIN_POTION,
        // Start healing when the Monk can use the potion's full 580 HP roll.
        580,
        ChaseMode::Chase,
    )
    .await?;

    use crate::gameplay_transport::kill_reward::DrainOutcome;
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    expected.mission[3] = 1;
    assert_eq!(State::read(h).await?, expected);

    use oteryn_protocol_oteryn::chat::{ChatLine, ChatSpeechMode};
    owner
        .states
        .chat
        .admit(session, "Visitor", owner.owner_now());
    let taunts = || {
        owner
            .states
            .chat
            .drain(session)
            .into_iter()
            .filter(|line| {
                matches!(line, ChatLine::Local {mode: ChatSpeechMode::MonsterSay, text, ..}
            if text == "YOU FOOL! NOW DIE AND SERVE ME IN HELL!")
            })
            .count()
    };
    // Let the first body expire, then defeat the successor and seal only that body.
    let expired = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .find(|body| body.item.production_key == "oteryn:item.tibia.i7535")
        .ok_or("first fresh corpse")?
        .item
        .item_instance_id;
    owner.drain_corpse_deadlines().await;
    assert!(
        owner.runtime.lock().await.spawn_point_creatures()[0]
            .2
            .is_none()
    );
    assert_eq!(taunts(), 0, "fresh remains cannot trigger the expiry taunt");
    let remaining: i64 = sqlx::query_scalar(
        "SELECT greatest(0,expires_at_unix_ms-floor(extract(epoch FROM clock_timestamp())*1000)::bigint)
         FROM game_spell_field_temporal_schedules
         WHERE item_instance_id=encode($1,'hex')::uuid AND source_stage=1 AND source_ordinal=0"
    )
    .bind(expired.as_slice())
    .fetch_one(&h.pool)
    .await?;
    tokio::time::sleep(std::time::Duration::from_millis(
        u64::try_from(remaining)? + 1,
    ))
    .await;
    owner.drain_corpse_deadlines().await;
    assert_eq!(taunts(), 1);
    let revived = {
        let runtime = owner.runtime.lock().await;
        let defender = runtime.spawn_point_creatures()[0]
            .2
            .ok_or("unsealed corpse must wake")?;
        assert_ne!(defender, boss.actor);
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|r| r.actor == defender)
            .ok_or("missing successor")?
    };
    owner.drain_corpse_deadlines().await;
    assert_eq!(
        owner.runtime.lock().await.spawn_point_creatures()[0].2,
        Some(revived.actor)
    );
    assert_eq!(taunts(), 0);
    super::elvenbane_combat_fixtures::fight_until_lethal(
        owner,
        admitted,
        revived.actor,
        revived.generation,
        super::annihilator_combat::PALADIN_POTION,
        580,
        ChaseMode::Chase,
    )
    .await?;
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    assert_eq!(State::read(h).await?, expected);

    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load_for(
        owner
            .quest_catalogue
            .as_deref()
            .ok_or("missing catalogue")?,
    )?;
    let reply = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/koshei/tomb-seal")
        .ok_or("seal reply")?;
    assert_eq!(
        reply.reply,
        [
            "At least I have it back, my precious amulet. I am glad you didn't use it! I allow you to ....ahh....enter door ..... ahh"
        ]
    );
    seal(expired, owner, admitted).await?;
    expected.mission[4] = 1;
    expected.items[4] = 0;
    assert_eq!(State::read(h).await?, expected);

    move_to(
        owner,
        admitted,
        at(door_position.x + 1, door_position.y, door_position.floor),
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, door_position, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(State::read(h).await?, expected);
    for (position, item, quantity) in [(legs, 5, 1), (platinum, 6, 50)] {
        super::desert_earned_route_fixtures::walk_to(
            owner,
            admitted,
            at(position.x + 1, position.y, position.floor),
        )
        .await?;
        assert_eq!(
            use_object(owner, admitted, position, 1).await?,
            UseDisposition::Committed
        );
        expected.items[item] = quantity;
        expected.completed = item == 6;
        assert_eq!(State::read(h).await?, expected);
        super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index)
            .await?;
    }

    let previous = *admitted;
    assert_eq!(
        owner
            .lose_control_for_cause(previous, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(7)?;
    *admitted = super::house_transfer_fixtures::resume_same_session(
        owner,
        previous.game_session_id,
        &token,
        10,
        previous.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        admitted.continuity.connection_generation,
        previous.continuity.connection_generation + 1
    );
    assert_eq!(
        use_object(owner, admitted, platinum, 1).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(State::read(h).await?, expected);

    super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index).await?;
    assert_eq!(State::read(h).await?, expected);
    assert_claims(h).await?;
    let xp = super::rottin_rewards_fixtures::experience(h).await?;
    let parked =
        super::full_world_support::position(owner, admitted.runtime_actor.ok_or("Koshei actor")?)
            .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Koshei logout fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        admitted.runtime_actor.ok_or("Koshei actor")?,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(120))
        .ok_or("Koshei logout clock")?;
    let actor = super::reward_journey_fixtures::reconnect(owner, admitted, h).await?;
    assert_eq!(
        super::full_world_support::position(owner, actor).await?,
        parked
    );
    super::reward_journey_fixtures::assert_hidden_journal(owner, admitted, journal_index).await?;
    assert_eq!(State::read(h).await?, expected);
    assert_eq!(
        use_object(owner, admitted, platinum, 1).await?,
        UseDisposition::NothingToUse
    );
    assert_claims(h).await?;
    assert_eq!(State::read(h).await?, expected);
    assert_eq!(super::rottin_rewards_fixtures::experience(h).await?, xp);
    Ok(())
}

async fn assert_claims(h: &Harness) -> TestResult {
    let records: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = records["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|row| &row["definition"])
        .find(|quest| quest["identity"]["key"] == QUEST)
        .ok_or("Koshei quest definition")?;
    assert_eq!(quest["shown_in_quest_log"], false);
    let mut expected = quest["claims"]
        .as_array()
        .ok_or("Koshei claim records")?
        .iter()
        .map(|claim| claim["key"].as_str().ok_or("Koshei claim key"))
        .collect::<Result<Vec<_>, _>>()?;
    expected.push(FORGE_COLLECT);
    expected.sort_unstable();
    let actual: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(actual, expected);
    Ok(())
}
