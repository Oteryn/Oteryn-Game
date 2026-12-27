//! Sinatuki Quest, Fandom spoiler 1003500. Premium player at the published Nibelor placement.
use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, MessageType, MovementFacing,
    MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
    decode_wire_envelope,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, DELTA_TYPE_NPC_CONVERSATION_V1,
    NpcIntentDisposition, NpcTalkIntent, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
    decode_npc_intent_result, encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks;

const NAME: &str = "sinatuki_full_journey";

#[test]
fn sinatuki_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Prepare only the earlier quests via their published Sven and Nilsor transitions.
// No Sinatuki track is touched until the player actually hands fish over.
async fn access(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    for (id, key) in [
        (
            900,
            "oteryn:quest-transition/quest/u8_0/barbarian_test/questline/npc_5",
        ),
        (
            901,
            "oteryn:quest-transition/quest/u8_0/the_ice_islands/questline/npc_19",
        ),
    ] {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "access fence")?
            .ok_or("access fence")?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let result = slot
            .commit_quest_transition(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: key.into(),
                    cause: QuestCause::Command(CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(id).map_err(debug)?,
                    )),
                },
                owner.quest_catalogue.clone().ok_or("catalogue")?,
            )
            .await
            .map_err(debug)?;
        assert!(
            matches!(result, QuestTransitionOutcome::Committed(_)),
            "{key}: {result:?}"
        );
    }
    Ok(())
}

fn scenario() -> TestResult {
    let name = NAME;
    let rules: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/reward-rule-bindings.json"
    )))?;
    let row = embedded_callbacks()?
        .iter()
        .find(|r| r.key == rules["template"].as_str().unwrap_or_default())
        .ok_or("Sinatuki template")?;
    let trout = rules["trout"].as_str().ok_or("trout")?;
    let perch = rules["perch"].as_str().ok_or("perch")?;
    let total = u32::try_from(rules["first"].as_u64().ok_or("first feeding")?)?;
    let contribution = rules["contribution"].as_str().ok_or("contribution")?;
    let reward = row.give.as_ref().ok_or("shards")?;
    assert_eq!(
        (reward.item.as_str(), reward.count),
        ("oteryn:item.tibia.i7290", 5)
    );
    assert_eq!(
        row.achievement.as_deref(),
        Some("oteryn:achievement/jamjam")
    );
    assert_eq!(total, 99);
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        owner.quest_catalogue = Some(Arc::new(
            load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));

        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        owner.premium_coordinator = Some(&premium);
        backpack(&h).await?;
        access(&owner, &admitted).await?;
        deps.initialize(&owner).await;
        let placement = shipped_placement(&row.npc)?;
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: i32::from(placement.x) - 1,
                        y: i32::from(placement.y),
                        floor: -i16::from(placement.floor),
                    },
                )
                .map_err(debug)?;
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: row.npc.clone(),
                            placements: vec![placement],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .next()
                .ok_or("Sinatuki placement")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        open_session(&owner, &mut admitted).await?;

        // Bought elsewhere. Keep the hundredth fish separate until the final request.
        let first = total / 2;
        let second = total - first;
        add_item(&h, 201, trout, first, 1).await?;
        add_item(&h, 202, perch, second, 2).await?;
        let check = async |stage, credited, done| -> TestResult {
            let state:(Option<i64>,Option<i64>,bool,i64)=sqlx::query_as(
            "SELECT (SELECT value FROM game_character_quest_tracks WHERE track_key=$1),
                    (SELECT value FROM game_character_quest_tracks WHERE track_key=$2),
                    EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$3 AND completed_character_revision IS NOT NULL),
                    (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$4)")
            .bind(&row.storage[0].track).bind(contribution).bind(&row.quest).bind(&row.achievement).fetch_one(&h.pool).await?;
            assert_eq!(state, (stage, credited, done, i64::from(done)));
            assert_eq!(
                carried(&h, &reward.item).await?,
                if done { i64::from(reward.count) } else { 0 }
            );
            Ok(())
        };
        check(None, None, false).await?;
        let feeding = rules["feeding_reply"].as_str().ok_or("feeding reply")?;
        talk(&mut owner, &mut admitted, npc, feeding).await?;
        assert_eq!(carried(&h, trout).await?, 0);
        assert_eq!(carried(&h, perch).await?, i64::from(second));
        check(Some(0), Some(i64::from(first)), false).await?;
        talk(&mut owner, &mut admitted, npc, feeding).await?;
        assert_eq!(carried(&h, perch).await?, 0);
        check(Some(1), Some(99), false).await?;
        // No final fish, no payout.
        talk(
            &mut owner,
            &mut admitted,
            npc,
            "Juk?? Jinuma ji quata chuqua! <seems to be confused>",
        )
        .await?;
        check(Some(1), Some(99), false).await?;
        add_item(&h, 203, perch, 1, 3).await?;
        talk(
            &mut owner,
            &mut admitted,
            npc,
            rules["final_reply"].as_str().ok_or("reward reply")?,
        )
        .await?;
        assert_eq!(carried(&h, perch).await?, 0);
        check(Some(2), Some(99), true).await?;
        add_item(&h, 204, trout, total + 1, 4).await?;
        talk(
            &mut owner,
            &mut admitted,
            npc,
            "Quatu, quata jusipa. Nguraka suq! <seems pleased and doesn't need anything else>",
        )
        .await?;
        assert_eq!(carried(&h, trout).await?, i64::from(total + 1));
        check(Some(2), Some(99), true).await?;
        drop(seal);
        h.cleanup().await
    })
}
fn shipped_placement(npc: &str) -> TestResult<NpcPlacement> {
    let entry = super::npc_placement_fixtures::published(npc)?.ok_or("shipped Sinatuki")?;
    let cell = &entry["cell"];
    assert_eq!(entry["direction"], "north");
    Ok(NpcPlacement {
        x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
        direction: MovementFacing::North,
    })
}

async fn open_session(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
    let session = admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            admitted.runtime_actor.ok_or("actor")?,
            session,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
        )
        .filter(|selected| selected.contains(CAPABILITY_NPC_SERVICE_V1))
        .ok_or("NPC capabilities")?;
    owner.refresh_quest_session(session, true).await;
    Ok(())
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    expected_reply: &str,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let first = admitted.continuity.next_command_id;
    let text = "nupi";
    let last = first.checked_add(2).ok_or("command ID")?;
    // A transport close ends NPC focus. Greet and hand in on the same connection.
    for (command_id, message) in [(first, "hi"), (first + 1, "chuqua"), (last, text)] {
        let payload = encode_npc_talk_intent(&NpcTalkIntent {
            npc_actor: npc,
            text: message.into(),
        })
        .map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
    }
    let serve = async {
        let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let receive = async {
        let mut results = Vec::new();
        let mut lines = Vec::new();
        loop {
            let frame = match read_frame(&mut client).await {
                Ok(frame) => frame,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::StateDelta => {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION
                        && delta.delta_type == DELTA_TYPE_NPC_CONVERSATION_V1
                    {
                        lines.extend(decode_npc_conversation(delta.payload).map_err(debug)?.lines);
                    }
                }
                MessageType::CommandResult => {
                    let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        .map_err(debug)?;
                    let disposition = NpcIntentDisposition::Ok;
                    assert_eq!(
                        decode_npc_intent_result(command.payload).map_err(debug)?,
                        disposition,
                        "{text}: command {}",
                        command.command_id,
                    );
                    results.push(command.command_id);
                    if command.command_id == last {
                        client.shutdown().await?;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(results, [first, first + 1, last], "{text}");
        let Some((greeting, reply)) = lines.split_first() else {
            return Err("missing Sinatuki greeting".into());
        };
        assert!(!greeting.is_empty());
        assert_eq!(
            reply,
            ["Chuqua jamjam!! Tiyopa Sinatuki?", expected_reply],
            "{text}"
        );
        Ok(())
    };
    let (end, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serve, receive),
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("{end:?}").into());
    };
    *admitted = next;
    result
}

async fn backpack(h: &Harness) -> TestResult {
    let mut fixture = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixture)
        .await?;
    mint_fixture(&mut fixture, 200, "oteryn:item.tibia.i2854", 1).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(200).as_slice()).bind(id(42).as_slice()).bind(id(245).as_slice())
        .execute(&mut *fixture).await?;
    fixture.commit().await?;
    Ok(())
}

async fn add_item(h: &Harness, seed: u8, item: &str, count: u32, ordinal: i64) -> TestResult {
    let mut fixture = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixture)
        .await?;
    seed_entry(&mut fixture, seed, item, count, ordinal).await?;
    fixture.commit().await?;
    Ok(())
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i
         JOIN game_item_container_entries e USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2",
    ).bind(id(41).as_slice()).bind(item).fetch_one(&h.pool).await?)
}

async fn mint_fixture(
    fixture: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    seed: u8,
    item: &str,
    count: u32,
) -> TestResult {
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(seed, item, "definition-r1", count),
    ))
    .execute(&mut **fixture)
    .await?;
    Ok(())
}

async fn seed_entry(
    fixture: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    seed: u8,
    item: &str,
    count: u32,
    ordinal: i64,
) -> TestResult {
    mint_fixture(fixture, seed, item, count).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::bigint,encode($6,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(200).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice())
        .bind(ordinal).bind(id(246).as_slice()).execute(&mut **fixture).await?;
    Ok(())
}
