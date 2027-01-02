//! Orockle has a live Hive Born task, but no entry into the authored six-task route.
use super::{
    Dependencies, TestResult,
    engworldchg_journals_fixtures::value,
    fixture::{Harness, debug, id, run},
    item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands},
    prepare_current_session,
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::{input_item, local},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{
    hive_access, shared_world_progress as hive,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition},
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
};

#[test]
fn orockle_antenna_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "war_against_the_hive",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED war_against_the_hive duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        Harness::create_with_admission_seed(admin, "war_against_the_hive", false, false)
            .await?
            .run_clean(play)
            .await
    })
}

async fn play(h: &Harness) -> TestResult {
    let definitions: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00300-00351.json"
    ))?;
    let quest = "oteryn:quest.authored.war_against_the_hive_quest";
    let definition = definitions["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|record| &record["definition"])
        .find(|row| row["identity"]["key"] == quest)
        .ok_or("War Against the Hive")?;
    let stages = &definition["recipe"]["stages"];
    let npc = format!(
        "oteryn:npc.{}",
        stages[0]["targets"][0]
            .as_str()
            .ok_or("quest giver")?
            .to_ascii_lowercase()
    );
    let placement =
        super::npc_placement_fixtures::published(&npc)?.ok_or("quest giver position")?;
    let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
    at.floor = -at.floor;
    let start = Position { x: at.x + 1, ..at };
    let binding = &hive::BINDINGS[0];
    let required = stages[1]["count"].as_i64().ok_or("antenna count")?;
    assert_eq!(binding.required, required);
    let callback = hive::callbacks()
        .into_iter()
        .find(|c| c.key == format!("{}0", hive::HIVE_OBJECTIVE_PREFIX))
        .ok_or("antenna")?;
    let target = callback.selector.position.ok_or("antenna position")?;
    let beside = Position {
        x: target.x + 1,
        ..target
    };
    let powder = callback.item_on_target.as_ref().ok_or("strange powder")?;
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
    let native = generation.native_gameplay().ok_or("native")?;
    let tile = crate::gameplay_transport::quest_callbacks::tile;
    let world = super::questpc8_native_slice::world_with_production_items(
        native,
        &[(
            target.x.min(at.x) - 3,
            target.y.min(at.y) - 3,
            target.x.max(at.x) + 3,
            target.y.max(at.y) + 3,
            target.floor,
        )],
        &[binding.appearance],
        tile(start),
    )?;
    // The Hive Born scheduler adds a bound object on top of the world terrain.
    assert!(
        world
            .facts()
            .create_world_change_callback_item(tile(target), binding.appearance)
    );
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let origin = local(start);
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content,
        )
        .ok_or("journal bounds")?,
    );
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;

    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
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

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    super::world_journey_day::publish(h, admitted.world_id, 1).await?;
    owner.reset_epoch = 1;
    let [orockle] =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, [&npc], [at]).await?;
    let mut supported = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    supported.push(CAPABILITY_NPC_SERVICE_V1);
    // The powder is used from the bag on a map object.
    supported.extend([4, 6, 11, 15, 18]);
    supported.sort_unstable();
    supported.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &supported,
        )
        .ok_or("NPC capability")?;
    let dialogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/events-dialogue.json"
    ))?;
    let active = hive::ACTIVE_TRACKS[0];
    for (id, (word, reply)) in (10000..).zip([
        ("hi", None),
        ("mission", Some("hive_shared_incomplete")),
        ("antenna", Some("hive_shared_accepted")),
        ("report", Some("hive_shared_incomplete")),
    ]) {
        let outcome = talk_outcome(&mut owner, &mut admitted, orockle, id, word).await?;
        assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{word}");
        if let Some(key) = reply {
            assert_eq!(
                outcome.conversation.ok_or("Orockle reply")?.lines,
                [dialogue[key].as_str().ok_or("dialogue line")?],
                "{word}"
            );
        }
        assert_eq!(value(h, binding.track).await?, 0);
        assert_eq!(value(h, hive_access::FAVOUR).await?, 0);
    }
    assert_eq!(value(h, active).await?, 1);
    // The accepted mission offers trade instead of delivering the s1 equipment.
    let tools: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
        ).bind(&powder.item).fetch_one(&h.pool).await?;
    assert_eq!(tools, 0);
    // Prepare the reusable powder sold by Orockle, never the objective or reward.
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "item fence")?
        .ok_or("item fence")?;
    input_item(
        &owner,
        fence.item_fence(),
        &Offering {
            position: start,
            item: powder.item.clone(),
            count: powder.count,
        },
        1,
        true,
    )
    .await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, local(beside)).await?;
    let index = native.item_index().ok_or("item index")?;
    let tool = index
        .definition_ref("Item", &powder.item, "definition-r1")
        .ok_or("powder")?;
    let pos = local(target);
    // Resolve both handles from each fresh inventory and map snapshot.
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            std::num::NonZeroU64::new(2).ok_or("antenna handle")?,
        )),
        use_with_position: None,
    })
    .map_err(debug)?;
    for count in 1..=required {
        super::explorer_society_journey_fixtures::allow_next_action(&mut owner)?;
        let operands = ExchangeOperands {
            current_source: Some(tool),
            selected_target: Some(SelectedTarget::OnMap(
                pos.x,
                pos.y,
                pos.floor,
                binding.appearance,
            )),
            ..Default::default()
        };
        let (next, result, _) = exchange_with_operands(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &payload,
            operands,
        )
        .await?;
        admitted = next;
        assert_eq!(result, UseDisposition::Committed, "antenna {count}");
        assert_eq!(value(h, binding.track).await?, count);
    }
    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, local(start)).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for (id, (word, reply)) in (10100..).zip([
        ("hi", None),
        ("report", Some("hive_shared_completed")),
        ("report", Some("hive_shared_incomplete")),
    ]) {
        let outcome = talk_outcome(&mut owner, &mut admitted, orockle, id, word).await?;
        assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{word}");
        if let Some(key) = reply {
            assert_eq!(
                outcome.conversation.ok_or("Orockle reply")?.lines,
                [dialogue[key].as_str().ok_or("dialogue line")?],
                "{word}"
            );
        }
        if word == "report" {
            assert_eq!(value(h, active).await?, 0);
            assert_eq!(value(h, binding.track).await?, 0);
            assert_eq!(
                value(h, hive_access::FAVOUR).await?,
                hive_access::favour_reward(0)
            );
            let receipts: (i64, i64) = sqlx::query_as(
                "SELECT count(*) FILTER (WHERE quest_key=$1 AND transition_key=$2),
                            count(*) FILTER (WHERE quest_key=$3)
                     FROM game_character_quest_receipts",
            )
            .bind(hive::HIVE_QUEST)
            .bind(binding.key)
            .bind(quest)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(receipts, (1, 0), "only the shared task pays, exactly once");
        }
    }
    eprintln!("OROCKLE_SLICE_EXECUTED {required} uses, one shared report, zero authored receipts");
    Ok(())
}
