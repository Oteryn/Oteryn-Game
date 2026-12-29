//! A free character with starter equipment. Prepare travel and five platinum for a spare Scum Bag.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use std::sync::Arc;

use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::{native_journal_description, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::questpc8_venore_fixtures::arrive_near;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition, NpcTradeSide,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use oteryn_gameplay_quests::quest::authored_bindings::Bindings;
use oteryn_gameplay_quests::quest::world_callbacks::NativeSelector;

#[test]
fn soul_seeing_through_ghost_sailor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "torch_voyage", false, false).await?;
        scenario_thread::with_fixture(h, async move |h| exercise(h).await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED torch_voyage duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let bindings = Bindings::parse(include_bytes!(
        "../../../../../../content/quests/authored-bindings/m01a-a-pirates-death-to-me.json"
    ))?;
    let callbacks: Vec<_> = bindings.world_callbacks().collect();
    let start = callbacks
        .iter()
        .find(|c| c.key.ends_with("/return-to-shore"))
        .and_then(|c| c.teleport)
        .ok_or("return to shore")?;
    let sites: Vec<_> = callbacks
        .iter()
        .filter_map(|c| c.selector.position)
        .collect();
    let world = super::qc_pinned_world::crop(native, start, &sites)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);

    let mut owner = deps.owner(h, &authority);

    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest log")?,
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    deps.bind_current_lease(&owner).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    assert!(
        owner
            .progression_binding(admitted.game_session_id)
            .is_some()
    );
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    voyage(&mut owner, &mut admitted, h, &bindings, start).await
}

const SMARALDA: &str = "oteryn:npc.smaralda";
const SCUM: &str = "oteryn:creature.spectral_scum";
const RAT: &str = "oteryn:creature.ghost_rat";
const BAG: u32 = 12237;
const DUSTER: u32 = 12123;

const fn position(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

fn tile(at: Position) -> TilePos {
    TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    to: StepDirection,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, to).await
}

async fn use_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    site: &NativeSelector,
) -> TestResult<UseDisposition> {
    let target = object_target(owner, tile(site.position), site.ordinal)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &target).await
}

async fn clear_roster(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    creature: &str,
    item: u32,
    track: &str,
    count: usize,
) -> TestResult {
    let roster = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(roster.len(), count);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let tool = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("native selected quest tool")?;
    let tools = carried(h, item).await?;
    for (index, member) in roster.iter().enumerate() {
        let target = {
            let runtime = owner.runtime.lock().await;
            assert!(runtime.matches_live_creature_identity(member.actor, creature.as_bytes()));
            runtime
                .read_actor_position(member.actor)
                .map_err(debug)?
                .position()
        };
        arrive_near(
            owner,
            admitted,
            tile(position(
                u16::try_from(target.x)?,
                u16::try_from(target.y)?,
                -i8::try_from(target.floor)?,
            )),
        )
        .await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("quest action clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(tool),
            use_with: Some(EntityRef {
                identity: member.actor.placement_identity(),
                generation: member.generation,
            }),
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let next = admitted.continuity.next_command_id;
        let response = wire(owner, admitted, next, COMMAND_TYPE_USE_INTENT, payload).await?;
        assert_eq!(
            decode_use_result(&response).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(stage(h, track).await?, Some(i64::try_from(index + 1)?));
        assert_eq!(
            carried(h, item).await?,
            tools,
            "the next creature can use the same tool"
        );
        assert!(
            !owner
                .runtime
                .lock()
                .await
                .matches_live_creature_identity(member.actor, creature.as_bytes())
        );
    }
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .is_empty()
    );
    Ok(())
}

async fn voyage(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    bindings: &Bindings,
    start: Position,
) -> TestResult {
    let quest = bindings.quests.first().ok_or("Torch quest")?;
    let track = |name: &str| {
        quest
            .tracks
            .iter()
            .find(|t| t.key.rsplit('/').next() == Some(name))
            .map(|t| t.key.as_str())
            .ok_or("Torch track")
    };
    let callbacks: Vec<_> = bindings.world_callbacks().collect();
    let site = |name: &str| {
        callbacks
            .iter()
            .find(|c| c.key.rsplit('/').next() == Some(name))
            .and_then(|c| c.selector.native.as_ref())
            .ok_or("Torch site")
    };
    let ball = site("crystal-ball")?;
    let cohort = site("manifest-scum")?.position;
    let inspect = site("inspect-upper-deck")?.position;
    let stairs = site("lower-deck")?.position;
    let duster = site("take-ghost-duster")?;
    let voyage = track("voyage")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let placements = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    install_published(owner, admitted, [SMARALDA], &placements).await?;

    // Only the Smaralda beside the ball is within talking distance.
    let smaralda = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .npcs
        .into_iter()
        .find(|npc| {
            (npc.position.x, npc.position.y)
                == (i32::from(ball.position.x) + 1, i32::from(ball.position.y))
        })
        .map(|npc| EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        })
        .ok_or("the Smaralda beside the crystal ball")?;

    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[
            CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
            oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
            oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        ],
    )?;
    assert_eq!(
        use_world(owner, admitted, ball).await?,
        UseDisposition::Rejected
    );
    talk(owner, admitted, smaralda, 200, "hi").await?;
    let question = talk(owner, admitted, smaralda, 201, "soul seeing").await?;
    assert!(question.iter().any(|s| s.contains("soul for this cycle")));
    let confirm = talk(owner, admitted, smaralda, 202, "yes").await?;
    assert!(confirm.iter().any(|s| s.contains("prepared for your fate")));
    assert_eq!(stage(h, track("s1")?).await?.unwrap_or_default(), 0);
    let torch = talk(owner, admitted, smaralda, 203, "yes").await?;
    assert!(torch.iter().any(|s| s.contains("Torch")));
    assert_eq!(stage(h, track("s1")?).await?, Some(1));
    for (id, keyword) in [(204, "soul seeing"), (205, "yes"), (206, "yes")] {
        let lines = talk(owner, admitted, smaralda, id, keyword).await?;
        if id == 206 {
            assert!(lines.iter().any(|s| s.contains("Torch")));
        }
    }
    talk(owner, admitted, smaralda, 207, "join").await?;
    talk(owner, admitted, smaralda, 208, "yes").await?;
    assert_eq!(stage(h, track("bag")?).await?, Some(1));
    assert_eq!(carried(h, BAG).await?, 1);
    talk_expecting(
        owner,
        admitted,
        smaralda,
        209,
        "join",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let spare = super::questpc8_trader::trade_intent(
        owner,
        smaralda,
        SMARALDA,
        &format!("oteryn:item.tibia.i{BAG}"),
        NpcTradeSide::Buy,
    )
    .await?;
    assert_eq!(spare.expected_unit_price, 500);
    super::questpc8_trader::prepare_item(owner, admitted, 3035, 5, 610).await?;
    let next = admitted.continuity.next_command_id;
    assert_eq!(
        super::grizzly_npc_fixtures::wire::trade(owner, admitted, h, next, &spare, None, false)
            .await?,
        [NpcIntentDisposition::Ok]
    );
    assert_eq!(carried(h, 3035).await?, 0);
    assert_eq!(carried(h, BAG).await?, 2);
    arrive(
        owner,
        admitted,
        tile(Position {
            y: cohort.y + 1,
            ..cohort
        }),
    )
    .await?;
    walk(owner, admitted, StepDirection::North).await?;
    assert_eq!(stage(h, voyage).await?, Some(1));
    clear_roster(owner, admitted, h, SCUM, BAG, track("captures")?, 5).await?;
    arrive(owner, admitted, tile(start)).await?;
    talk(owner, admitted, smaralda, 210, "hi").await?;
    talk(owner, admitted, smaralda, 211, "join").await?;
    assert_eq!(stage(h, voyage).await?, Some(2));
    assert_eq!(
        use_world(owner, admitted, ball).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, voyage).await?, Some(3));
    let upper = callbacks
        .iter()
        .find(|c| c.key.ends_with("/crystal-ball"))
        .and_then(|c| c.teleport)
        .ok_or("upper deck")?;
    assert_eq!(at(owner, admitted).await?, upper);
    arrive(
        owner,
        admitted,
        tile(Position {
            x: inspect.x - 1,
            ..inspect
        }),
    )
    .await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(stage(h, voyage).await?, Some(4));
    let landing = Position {
        x: stairs.x - 1,
        ..stairs
    };
    arrive(owner, admitted, tile(landing)).await?;
    walk(owner, admitted, StepDirection::East).await?;
    let lower = at(owner, admitted).await?;
    assert_eq!(lower.floor, duster.position.floor);
    assert_eq!(stage(h, voyage).await?, Some(5));
    assert_eq!(stage(h, track("deck-admitted")?).await?, Some(1));
    arrive_near(owner, admitted, tile(duster.position)).await?;
    assert_eq!(
        use_world(owner, admitted, duster).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, track("duster")?).await?, Some(1));
    assert_eq!(carried(h, DUSTER).await?, 1);
    let deck = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(deck.len(), 6);
    for (index, member) in deck.iter().enumerate() {
        let is_pirate = owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(member.actor, SCUM.as_bytes());
        if is_pirate {
            let command = admitted.continuity.next_command_id;
            super::grizzly_npc_fixtures::questpc8_campaign::lethal(
                owner,
                admitted,
                member.actor,
                SCUM,
                command,
                1 + u16::try_from(index)?,
            )
            .await?;
        }
    }
    assert_eq!(stage(h, track("deck-pirates")?).await?, Some(3));
    clear_roster(owner, admitted, h, RAT, DUSTER, track("rats")?, 3).await?;

    arrive(owner, admitted, tile(lower)).await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, landing);
    arrive(owner, admitted, tile(upper)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, start);
    talk(owner, admitted, smaralda, 212, "hi").await?;
    let rewarded = talk(owner, admitted, smaralda, 213, "report").await?;
    assert!(
        rewarded
            .iter()
            .any(|line| line.contains("lower deck is safe"))
    );
    assert_eq!(stage(h, voyage).await?, Some(6));
    talk_expecting(
        owner,
        admitted,
        smaralda,
        214,
        "report",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    for (item, quantity) in [(5927, 1), (3035, 20), (14751, 1)] {
        assert_eq!(carried(h, item).await?, quantity);
    }
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity::bigint
         FROM game_item_instances bag
         JOIN (SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
               UNION ALL SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries) e
         ON e.parent_item_instance_id=bag.item_instance_id
         JOIN game_item_instances child ON child.item_instance_id=e.item_instance_id
         WHERE bag.definition_production_key='oteryn:item.tibia.i5927' AND bag.lifecycle=1
         ORDER BY child.definition_production_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        contents,
        [
            ("oteryn:item.tibia.i14751".into(), 1),
            ("oteryn:item.tibia.i3035".into(), 20)
        ]
    );
    let awards: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements
         WHERE account_id=encode($1,'hex')::uuid ORDER BY achievement_key LIMIT 2",
    )
    .bind(id(40).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(awards, ["oteryn:achievement/ghost_sailor"]);
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(&quest.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let journal = native_journal_description(
        owner,
        *admitted,
        "A Pirate's Death to Me",
        "The Torch voyage",
        true,
    )
    .await?;
    assert!(journal.contains("Smaralda"));
    Ok(())
}
