//! The Crystal Dreamers Challenge chest through the native quest reward owner.
use super::fixture::{Harness, debug, id};
use super::quest_callbacks_fixtures::{source_world, wire_use_targets_retained};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::content::world_reward_claims::{REWARD_CLAIM_SHARDS, bind_reward_claims};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, authored_bindings::Bindings};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use serde_json::{Value, json};
use std::sync::Arc;

const CLAIM: &str = "oteryn:reward-claim.quest.u7_9.dreamers_challenge.bplong_sword";
const CALLBACK: &str = "oteryn:quest-reward/train5-dreamers-challenge-chest";
const QUEST: &str = "oteryn:quest.dreamer_s_challenge_quest";
const TRACK: &str = "oteryn:quest-progress/train5/dreamers-challenge/chest";

#[test]
fn train5_native_claim_mints_exact_child_text() -> TestResult {
    exercise(false)
}

#[test]
fn train5_native_claim_rejects_swapped_or_changed_child_text() -> TestResult {
    exercise(true)
}

fn claim_definition() -> TestResult<Value> {
    for shard in REWARD_CLAIM_SHARDS {
        let shard: Value = serde_json::from_str(shard)?;
        let records = shard["records"].as_array().ok_or("reward claim records")?;
        if let Some(record) = records
            .iter()
            .find(|record| record["definition"]["identity"]["key"] == CLAIM)
        {
            return Ok(record["definition"].clone());
        }
    }
    Err("pinned Dreamers Challenge claim missing".into())
}

fn catalogue(
    revision: &str,
    digest: &str,
    root: &str,
    children: &[(String, i64, Option<String>)],
    index: u16,
    body: &str,
) -> TestResult<Arc<QuestStateCatalogue>> {
    let contents: Vec<_> = children
        .iter()
        .map(|(item, count, _)| json!({"item":item,"count":count}))
        .collect();
    let bindings = Bindings::parse(&serde_json::to_vec(&json!({
        "schema":1,"quests":[{
            "quest":QUEST,"recipe_sha256":"1".repeat(64),"sources":["Crystal 201189f8 chest.lua:2116"],
            "tracks":[{"key":TRACK,"initial":0,"minimum":0,"maximum":1}],
            "stages":[{"key":"chest","completes":false,"trigger":{
                "kind":"npc_dialogue","callback":{
                    "key":CALLBACK,"quest":QUEST,"npc":"","keywords":[],"topic":0,"next_topic":0,
                    "world_claim":{"key":CLAIM,"revision":revision,"authority_sha256":digest},
                    "storage":[{"track":TRACK,"minimum":0,"maximum":0,"set":1}],
                    "give":{"item":root,"count":1,"contents":contents,
                        "text":{"contents":[{"index":index,"text":body}]}},
                    "take":[],"present":[],"outfit":null,"achievement":null,
                    "reply":["You have found a reward."],"sources":["Crystal 201189f8 chest.lua:2116"]
                }
            }}]
        }]
    }))?)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("fixture revision")?;
    Ok(Arc::new(bindings.attach(&base)?))
}

fn exercise(check_mismatches: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "train5_child_text", false, false).await?;
        prepare_current_session(&harness).await?;
        eprintln!("POSTGRES_CASE_STARTED train5_native_claim_child_text");

        let mut definition = claim_definition()?;
        let placement = definition["placements"][0]
            .as_object_mut()
            .ok_or("placement")?;
        // Keep the exact pinned allocation. The fixture callback owns the track
        // write for this route, so it replaces the separate chest transition.
        placement.remove("quest_transition");
        placement.insert("reward_callback".into(), CALLBACK.into());
        let source = &placement["source_binding"]["project_position"];
        let chest = (
            u16::try_from(source["x"].as_u64().ok_or("chest x")?)?,
            u16::try_from(source["y"].as_u64().ok_or("chest y")?)?,
            -i8::try_from(source["z"].as_u64().ok_or("chest z")?)?,
        );
        let appearance = u16::try_from(
            placement["appearance_tibia_id"]
                .as_u64()
                .ok_or("chest appearance")?,
        )?;
        let recipe = &definition["native_contents"]["placements"][0];
        let uid = u16::try_from(recipe["unique_id"].as_u64().ok_or("chest uid")?)?;
        let root = recipe["root"]["key"].as_str().ok_or("reward root")?;
        let expected = recipe["contents"]
            .as_array()
            .ok_or("children")?
            .iter()
            .map(|child| -> TestResult<_> {
                Ok((
                    child["item"]["key"]
                        .as_str()
                        .ok_or("child item")?
                        .to_owned(),
                    child["count"].as_i64().ok_or("child count")?,
                    child["text"].as_str().map(str::to_owned),
                ))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let body = expected
            .first()
            .and_then(|child| child.2.as_deref())
            .ok_or("pinned book body")?;
        assert_eq!(expected[0].0, "oteryn:item.tibia.i2816");
        assert_eq!(body.len(), 478);
        let world = source_world(chest, uid, appearance, 0)?;
        let shard = json!({"records":[{"definition":definition}]}).to_string();
        let report = bind_reward_claims(world.base().as_ref(), &[&shard], &|_| true)?;
        assert_eq!(
            report.served.len(),
            1,
            "pinned callback chest must bind: {report:?}"
        );
        let claim = &report.served[0];
        let bound = claim.placements.first().ok_or("bound chest")?;
        assert_eq!(bound.reward_callback.as_deref(), Some(CALLBACK));
        let digest: String = claim
            .authority_digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();

        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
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
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let position = MovementLocalPosition {
            x: i32::from(chest.0) - 1,
            y: i32::from(chest.1),
            floor: -i16::from(chest.2),
        };
        let frame = activated_pin.frame_binding().digest();
        let server = generation.identity().server_artifact_digest();
        let client = generation.identity().client_artifact_digest();
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            server,
            client,
            frame,
            world.map_revision_digest(),
            (position.x, position.y, position.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, position)
            .map_err(debug)?;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(server.as_slice()).bind(client.as_slice()).bind(frame.as_slice())
            .execute(&harness.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        harness
            .root
            .initialize_admission_equipment(
                &authority,
                &harness.node,
                &fence,
                server,
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        harness
            .root
            .grant_starter_items(
                &authority,
                &harness.node,
                &fence,
                &NativeItemWeights(native),
                &template,
            )
            .await
            .map_err(debug)?;

        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&bound.bundle_placement_key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.runtime_actor = Some(deps.actor);
        admitted.item_fence = Some(fence);
        let valid = catalogue(claim.revision.as_str(), &digest, root, &expected, 0, body)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(Arc::clone(&valid));
        assert!(
            owner
                .states
                .quest_callbacks
                .reward_claims_fixture
                .set(vec![shard])
                .is_ok()
        );
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        deps.initialize(&owner).await;

        if check_mismatches {
            let changed = format!("i{}", body.strip_prefix('I').ok_or("pinned book opening")?);
            for (command, index, text) in [(1, 1, body), (2, 0, changed.as_str())] {
                owner.quest_catalogue = Some(catalogue(
                    claim.revision.as_str(),
                    &digest,
                    root,
                    &expected,
                    index,
                    text,
                )?);
                let result =
                    wire_use_targets_retained(&owner, &mut admitted, &[(command, &target)]).await?;
                assert_eq!(
                    result,
                    [(CommandStatus::Rejected, UseDisposition::Rejected)],
                    "child text variant {command}"
                );
                let writes: (i64, i64, i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_reward_claim_mint_reservations WHERE claim_production_key=$1),
                            (SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1),
                            (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$2),
                            (SELECT COALESCE(max(value),0) FROM game_character_quest_tracks WHERE track_key=$3)",
                ).bind(CLAIM).bind(QUEST).bind(TRACK).fetch_one(&harness.pool).await?;
                assert_eq!(writes, (0, 0, 0, 0), "child text variant {command}");
                let bag = harness
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("backpack")?;
                assert!(bag.entries.is_empty(), "child text variant {command}");
            }
        }

        // A matching control proves that the refusals came from the metadata
        // checks on an otherwise eligible placement.
        owner.quest_catalogue = Some(valid);
        let command = admitted.continuity.next_command_id;
        let uses = wire_use_targets_retained(
            &owner,
            &mut admitted,
            &[
                (command, &target),
                (command, &target),
                (command + 1, &target),
            ],
        )
        .await?;
        assert_eq!(
            uses,
            [
                (CommandStatus::Accepted, UseDisposition::Committed),
                (CommandStatus::DuplicateReplay, UseDisposition::Committed),
                (CommandStatus::Rejected, UseDisposition::Rejected),
            ]
        );

        let bag = harness
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        assert_eq!(bag.entries.len(), 1);
        let item = &bag.entries[0].item;
        assert_eq!(item.definition.production_key, root);
        assert_eq!(item.quantity, 1);
        let actual: Vec<(String, i64, Option<String>)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,t.text
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             LEFT JOIN game_item_texts t USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
        )
        .bind(item.item_instance_id.as_slice())
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(actual, expected);
        let writes: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1),
                    (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$2),
                    (SELECT value FROM game_character_quest_tracks WHERE track_key=$3)",
        ).bind(CLAIM).bind(QUEST).bind(TRACK).fetch_one(&harness.pool).await?;
        assert_eq!(writes, (1, 1, 1));

        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
