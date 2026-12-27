//! Follow Captain Haba on the retained map, without seeding quest progress.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    explorer_brooch_journey_fixtures::assert_at,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    m39_bone_journey_fixtures::{carried, stage},
    prepare_current_session,
    quest_world_callbacks_fixtures::{callback, local},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
    questpc8_trader::{prepare_item, say, teleport, trade_intent},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{
    ChannelRuntimeV1, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::{
    connection::FirstEntryOutcome,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    sea_serpent::{FISH, QUEST, TELESCOPE, TRACKS},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    npc_service::{NpcIntentDisposition, NpcTradeSide},
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};
use serde_json::Value;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn haba_hunt_unlocks_both_dives_once() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "haba_hunt", false, false).await?;
        scenario_thread::with_fixture(h, journey).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn repository() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn placements(key: &str) -> TestResult<[NpcPlacement; 2]> {
    let root = repository();
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/npc-placements/index.json"),
    )?)?;
    let mut placements = Vec::new();
    for shard in index["shards"].as_array().ok_or("NPC shards")? {
        let document: serde_json::Value = serde_json::from_slice(&std::fs::read(
            root.join(shard.as_str().ok_or("NPC shard path")?),
        )?)?;
        for record in document["records"].as_array().ok_or("NPC records")? {
            let d = &record["declaration"];
            if d["npc"] == key {
                assert_eq!(d["direction"], "north");
                let c = &d["cell"];
                placements.push(NpcPlacement {
                    x: u16::try_from(c["x"].as_u64().ok_or("NPC x")?)?,
                    y: u16::try_from(c["y"].as_u64().ok_or("NPC y")?)?,
                    floor: -i8::try_from(c["floor"].as_u64().ok_or("NPC floor")?)?,
                    direction: MovementFacing::North,
                });
            }
        }
    }
    placements.sort_by_key(|p| p.x.abs_diff(TELESCOPE.position.x));
    placements
        .try_into()
        .map_err(|_| "expected ship and shore Haba".into())
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn journey(h: &Harness) -> TestResult {
    let rules: Value = serde_json::from_slice(&std::fs::read(
        repository().join("content/dialogues/quest-rules/quest-batch3-q115-sea-serpent.json"),
    )?)?;
    assert_eq!(rules["quest"], QUEST);
    let npc = rules["rules"][0]["npc"].as_str().ok_or("Haba")?;
    let [ship, shore] = placements(npc)?;
    let origin = Position {
        x: shore.x - 1,
        y: shore.y,
        floor: shore.floor,
    };
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    prepare_current_session(h).await?;
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let up = callback("sea-serpent-lookout-up")?;
    let (world, _) = super::source_world_crop::compiled_regions_with_diagnostics(
        tile(up.selector.position.ok_or("lookout")?),
        tile(Position {
            floor: TELESCOPE.position.floor,
            ..origin
        }),
        tile(origin),
        native,
    )?;
    let cells = world
        .movement_cells(activated_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(origin);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated_pin.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        3, // Player, Svargrond captain, open-sea captain.
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    runtime
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: npc.into(),
                    placements: vec![ship, shore],
                }],
            },
            |key| key == npc,
            true,
        )
        .map_err(debug)?;
    let entity = |p: &NpcPlacement| -> TestResult<EntityRef> {
        for n in runtime.visible_entities().npcs {
            if runtime.npc_key(n.actor) == Some(npc)
                && runtime
                    .read_scene_actor_position(n.actor)
                    .map_err(debug)?
                    .position()
                    .x
                    == i32::from(p.x)
            {
                return Ok(EntityRef {
                    identity: n.actor.placement_identity(),
                    generation: n.generation,
                });
            }
        }
        Err("missing placed captain".into())
    };
    let dock = entity(&shore)?;
    let deck = entity(&ship)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            deps.admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated_pin).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = crate::durability::starter_grant::StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;

    let model = crate::content::NpcDataCatalogue::load(
        &repository().join("content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    let talk_book = Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(
            &model,
            &[npc],
        ),
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    deps.initialize(&owner).await;
    admit(&mut owner, &mut admitted, talk_book).await?;
    let quest_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("first admission quest fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        quest_fence,
    ));
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    // Fandom and the quest definition require level 61 and Premium. Prove that
    // the acceptance cannot start the journal below the threshold.
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 60).await?;
    eprintln!("Haba level 60");
    let first = admitted.continuity.next_command_id;
    let mut attempts = Vec::new();
    for (offset, word) in ["hi", "mission", "yes"].into_iter().enumerate() {
        use oteryn_protocol_oteryn::npc_service::{NpcTalkIntent, encode_npc_talk_intent};
        attempts.push((
            first + u64::try_from(offset)?,
            7,
            encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: dock,
                text: word.into(),
            })
            .map_err(debug)?,
        ));
    }
    let replies =
        super::questl2_fixture::wire_sequence(&mut owner, &mut admitted, attempts).await?;
    for reply in &replies[..2] {
        assert_eq!(
            oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(reply).map_err(debug)?,
            NpcIntentDisposition::Ok
        );
    }
    assert_eq!(stage(h, FISH).await?, None);
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 61).await?;
    eprintln!("Haba fish");
    deliveries(&mut owner, &mut admitted, h, dock, &rules).await?;
    let mut next = admitted.continuity.next_command_id;
    let owner = &mut owner;
    let admitted = &mut admitted;
    let aboard = rules["tracks"][2]["key"].as_str().ok_or("aboard")?;
    eprintln!("Haba departure");
    say(owner, admitted, dock, &mut next, &["hunt", "yes"]).await?;
    assert_eq!(stage(h, TRACKS[0]).await?, Some(1));
    assert_eq!(stage(h, aboard).await?, Some(1));
    let landing: Position =
        serde_json::from_value(rule(&rules, "depart-0")?["effects"][3]["position"].clone())?;
    assert_at(owner, admitted, tile(landing)).await?;
    let captain = Position {
        x: ship.x - 1,
        y: ship.y,
        floor: ship.floor,
    };
    teleport(owner, admitted, local(captain)).await?;
    say(owner, admitted, deck, &mut next, &["instructions"]).await?;
    let crane = callback("sea-serpent-bait")?;
    let bait = &crane.item_on_target.as_ref().ok_or("bait")?.item;
    let mast = up.teleport.ok_or("mast")?;
    let down = callback("sea-serpent-lookout-down")?;
    assert_eq!(
        down.selector.position,
        Some(Position {
            y: mast.y + 1,
            ..mast
        })
    );
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut reports = 0;
    let mut purchases = 0;
    loop {
        assert!(
            Instant::now() < deadline,
            "hunt timeout after {reports} reports"
        );
        assert_eq!(stage(h, TRACKS[0]).await?, Some(1));
        assert_eq!(stage(h, TRACKS[4]).await?.unwrap_or_default(), 0);
        if stage(h, TRACKS[1]).await?.unwrap_or_default() == 0 {
            if carried(h, number(bait)?).await? == 0 {
                // Prepare only the coins for this purchase. Haba sells the actual bait.
                purchases += 1;
                let next = admitted.continuity.next_command_id;
                let mut intent = trade_intent(owner, deck, npc, bait, NpcTradeSide::Buy).await?;
                assert_eq!(intent.expected_unit_price, 50);
                intent.quantity = 10;
                prepare_item(owner, admitted, 3035, 5, 610 + purchases).await?;
                assert_eq!(
                    super::grizzly_npc_fixtures::wire::trade(
                        owner, admitted, h, next, &intent, None, false
                    )
                    .await?,
                    [NpcIntentDisposition::Ok]
                );
                assert_eq!(carried(h, 3035).await?, 0);
                assert_eq!(carried(h, number(bait)?).await?, 10);
            }
            set_bait(owner, admitted, h).await?;
        }

        let from = up.selector.position.ok_or("ladder")?;
        teleport(
            owner,
            admitted,
            local(Position {
                x: from.x - 1,
                ..from
            }),
        )
        .await?;
        step(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            StepDirection::East,
        )
        .await?;

        assert_at(owner, admitted, tile(mast)).await?;
        let direction = lookout(owner, admitted, h, deadline).await?;
        if direction == 0 {
            assert!(reports > 0);
            assert_eq!(stage(h, TRACKS[0]).await?, Some(2));
            assert_eq!(stage(h, TRACKS[4]).await?, Some(1));
            refuse_replay(owner, admitted, h).await?;
        }
        step(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            StepDirection::South,
        )
        .await?;
        assert_at(owner, admitted, tile(down.teleport.ok_or("deck")?)).await?;
        teleport(owner, admitted, local(captain)).await?;
        let mut next = admitted.continuity.next_command_id;
        if direction == 0 {
            say(owner, admitted, deck, &mut next, &["caves"]).await?;
            break;
        }
        let word = match direction {
            1 => "straight",
            2 => "starboard",
            3 => "larboard",
            4 => "speed",
            _ => return Err("invalid direction".into()),
        };
        say(owner, admitted, deck, &mut next, &[word]).await?;
        assert_eq!(stage(h, TRACKS[2]).await?.unwrap_or_default(), 0);
        assert_eq!(stage(h, TRACKS[3]).await?, Some(1));
        reports += 1;
    }
    eprintln!("Haba access earned after {reports} reports, {purchases} purchases");
    dives(owner, admitted, h).await
}

// A wire exchange reconnects for every command. A rejected move may be
// retried once only if the actor has not moved, even by a callback.
async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    direction: StepDirection,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    let actor = admitted.runtime_actor.ok_or("diver actor")?;
    let session = admitted.game_session_id;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    for id in [command, command + 1] {
        owner.clock_origin -= Duration::from_secs(2);
        assert_eq!(id, admitted.continuity.next_command_id);
        let response = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        let result = decode_step_result(&response).map_err(debug)?;
        if result == StepDisposition::Moved {
            return Ok(());
        }
        let runtime = owner.runtime.lock().await;
        assert_eq!(runtime.read_actor_position(actor).map_err(debug)?, before);
        let states = owner.states.spell_states.lock().await;
        eprintln!(
            "Haba step {id} {direction:?} {result:?} at {:?} allowed={} reserved={} dead={} pending={} speed={:?}",
            before.position(),
            runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none()),
            runtime.actor_spell_reserved(actor),
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
            runtime.actor_active_speed_delta(actor, Some(session), owner.owner_now())
        );
        assert_eq!(result, StepDisposition::Rejected);
    }
    Err(format!("could not move {direction:?} from {:?}", before.position()).into())
}

async fn set_bait(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let crane = callback("sea-serpent-bait")?;
    let bait = &crane.item_on_target.as_ref().ok_or("bait")?.item;
    let before = carried(h, number(bait)?).await?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;

    let target = crane.selector.native.as_ref().ok_or("crane")?;
    teleport(
        owner,
        admitted,
        local(Position {
            y: target.position.y + 1,
            ..target.position
        }),
    )
    .await?;
    let key = crate::map::view::placement_key(tile(target.position), target.ordinal)
        .ok_or("crane placement")?;
    assert!(
        crate::gameplay_transport::quest_callbacks::matches(
            owner.bundle_map().ok_or("ship map")?,
            &crane,
            key
        ),
        "retained crane must match the bait callback"
    );
    let item = native
        .item_index()
        .and_then(|idx| idx.definition_ref("Item", bait, "definition-r1"))
        .ok_or("bait item")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(item),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(object_target(
            owner,
            tile(target.position),
            target.ordinal,
        )?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    // Keep the client connected through the result, including map resyncs.
    owner.clock_origin -= Duration::from_secs(2);
    let (after, result, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(item),
    )
    .await?;
    *admitted = after;
    assert_eq!(result, UseDisposition::Committed);
    assert_eq!(carried(h, number(bait)?).await?, before - 1);
    assert_eq!(stage(h, TRACKS[1]).await?, Some(1));

    Ok(())
}

async fn observe(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<UseDisposition> {
    let telescope = object_target(owner, tile(TELESCOPE.position), TELESCOPE.ordinal)?;
    use_target(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        &telescope,
    )
    .await
}

async fn lookout(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    deadline: Instant,
) -> TestResult<i64> {
    loop {
        assert!(Instant::now() < deadline, "no sighting before deadline");
        assert_eq!(observe(owner, admitted).await?, UseDisposition::Committed);
        let observation = stage(h, TRACKS[5]).await?.ok_or("no observation")?;
        let direction = stage(h, TRACKS[2]).await?.unwrap_or_default();
        eprintln!(
            "Haba observation={observation} direction={direction} next={}",
            admitted.continuity.next_command_id
        );
        match observation {
            3 => {
                assert_eq!(direction, 0);
                assert_eq!(stage(h, TRACKS[1]).await?, Some(1));
                continue;
            }
            4 => assert_eq!(direction, 4),
            5 => assert_eq!(direction, 0),
            6..=17 => assert_eq!(direction, 1 + (observation - 6) % 3),
            _ => return Err(format!("unexpected observation {observation}").into()),
        }
        return Ok(direction);
    }
}

async fn refuse_replay(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let key = callback("sea-serpent-telescope")?.key;
    let receipts = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(&key)
        .fetch_one(&h.pool)
    };
    let before = receipts().await?;
    assert!(before > 0);
    assert_eq!(observe(owner, admitted).await?, UseDisposition::Rejected);
    assert_eq!(receipts().await?, before);
    assert_eq!(stage(h, TRACKS[0]).await?, Some(2));
    assert_eq!(stage(h, TRACKS[4]).await?, Some(1));
    assert_eq!(stage(h, TRACKS[5]).await?, Some(5));
    Ok(())
}

async fn dives(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::shards_research_fixtures::{equip_diving_helmet, grant_diving_helmet};
    for (name, direction) in [
        ("sea-serpent-dive-north", StepDirection::North),
        ("sea-serpent-dive-south", StepDirection::South),
    ] {
        let dive = callback(name)?;
        let trigger = dive.selector.native.ok_or("vortex")?.position;
        let north = direction == StepDirection::North;
        let approach = Position {
            y: if north { trigger.y + 1 } else { trigger.y - 1 },
            ..trigger
        };
        teleport(owner, admitted, local(approach)).await?;
        if north {
            // A carried Helmet of the Deep bought elsewhere is insufficient.
            grant_diving_helmet(owner, admitted, approach, 900).await?;
            step(
                owner,
                admitted,
                admitted.continuity.next_command_id,
                direction,
            )
            .await?;
            assert_at(owner, admitted, tile(approach)).await?;
            equip_diving_helmet(owner, admitted, h, 3659).await?;
        }
        step(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            direction,
        )
        .await?;
        assert_at(owner, admitted, tile(dive.teleport.ok_or("caves")?)).await?;
        assert_eq!(stage(h, TRACKS[4]).await?, Some(1));
    }
    Ok(())
}

fn number(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("item key")?
        .parse()?)
}

fn rule<'a>(rules: &'a Value, name: &str) -> TestResult<&'a Value> {
    let key = format!("oteryn:quest-npc/sea-serpent/{name}");
    rules["rules"]
        .as_array()
        .ok_or("rules")?
        .iter()
        .find(|r| r["key"] == key)
        .ok_or_else(|| key.into())
}

async fn admit(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    talk_book: Arc<crate::gameplay_transport::npc_talk::NpcTalkBook>,
) -> TestResult {
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.states.chat.install_npc_talk(talk_book);
    admit_chat(owner, admitted);
    // World Interaction needs World Map View before any tool-on-map command can decode.
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 16, 18],
    )?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1)
    );
    Ok(())
}

fn admit_chat(owner: &ComposedFreshAdmission<'_, '_, '_>, admitted: &AdmittedSession) {
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Haba witness", owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);
}

async fn deliveries(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    dock: EntityRef,
    rules: &Value,
) -> TestResult {
    assert_eq!(stage(h, FISH).await?, None);
    let mut next = admitted.continuity.next_command_id;
    say(owner, admitted, dock, &mut next, &["mission", "yes"]).await?;
    assert_eq!(stage(h, FISH).await?, Some(1));
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        admitted,
        dock,
        &[(next, "hi"), (next + 1, "bait")],
    )
    .await?;
    assert_eq!(stage(h, FISH).await?, Some(1));
    next = admitted.continuity.next_command_id;
    for n in 1..=4 {
        let row = rule(rules, &format!("fish-{n}"))?;
        let take = &row["effects"][0];
        let item = number(take["item"].as_str().ok_or("fish")?)?;
        let count = u16::try_from(take["count"].as_u64().ok_or("count")?)?;
        prepare_item(owner, admitted, item, count, 600 + n).await?;
        assert_eq!(carried(h, item).await?, i64::from(count));
        say(owner, admitted, dock, &mut next, &["bait"]).await?;
        assert_eq!(stage(h, FISH).await?, Some(i64::try_from(n + 1)?));
        assert_eq!(carried(h, item).await?, 0);
    }
    Ok(())
}
