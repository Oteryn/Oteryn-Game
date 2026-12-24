//! Skjaar's paid quiz and the map USE path for the earned crypt key.
use super::classic_quests_fixtures::{talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::wire;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionRequest};
use crate::foundation::{ChannelContentPin, CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

const NPC: &str = "oteryn:npc.skjaar";
const DONATION: &str = "oteryn:quest-reward/skjaar-quiz-donation";
const KEY: &str = "oteryn:quest-reward/skjaar-key-3142";
const GATE: TilePos = TilePos {
    x: 32448,
    y: 32042,
    floor: -8,
};
const DOOR: TilePos = TilePos {
    x: 32450,
    y: 32044,
    floor: -8,
};
const START: TilePos = TilePos {
    x: 32448,
    y: 32041,
    floor: -8,
};
const ARMOR: TilePos = TilePos {
    x: 32451,
    y: 32048,
    floor: -8,
};
const HELMET: TilePos = TilePos {
    x: 32455,
    y: 32048,
    floor: -8,
};

#[test]
fn noble_armor_postgres_skjaar_quiz_earns_key_and_opens_both_claims() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("noble-armor-earned", || scenario(false, false))
}

#[test]
fn noble_armor_postgres_wrong_answer_capacity_and_replay_preserve_payment() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("noble-armor-refusals", || scenario(true, false))
}

#[test]
fn noble_armor_skjaar_reconnect_recovers_donation_and_key_acknowledgements() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("noble-armor-reconnect", || scenario(false, true))
}

const RESUME_CAPABILITIES: &[u32] = &[3, 4, 6, 11, 15, 18];

async fn recover_skjaar_ack(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    expected_reply: &str,
) -> TestResult<u64> {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

    let actor = admitted.runtime_actor.ok_or("live actor")?;
    let session = admitted.game_session_id;
    let id = admitted.continuity.next_command_id;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let owner = &*owner;
    owner
        .states
        .npc_conversations
        .fixture_interrupt_quest_dialogue_commit(session, id)?;
    let commands = &owner.states.command_ingress;
    let command = CommandRef::new(session, CommandId::new(id).map_err(debug)?);
    let mut stream = SessionCommandStream::open(Some(commands), admitted).ok_or("original stream")?;
    assert!(matches!(
        stream.begin(id, admitted.continuity.connection_generation, admitted.continuity.server_sequence, false),
        Ok(CommandAction::Execute)
    ));
    let outcome = owner.npc_talk(
        actor,
        UseCommand { game_session_id: session, command_id: id, item_fence: Some(fence.item_fence()) },
        NpcTalkIntent { npc_actor: npc, text: "yes".into() },
    ).await;
    assert!(outcome.unknown, "the committed reply must be held");
    admitted.continuity.next_command_id = stream.next_command_id();
    drop(stream);
    assert!(commands.reconcilable(command));

    *admitted = reconnect(owner, *admitted, RESUME_CAPABILITIES).await?;
    assert!(commands.original_terminalized(command));
    owner.npc_session_open(session).await;
    // A recovered reward callback retains its reply for the resumed connection.
    let (recovered, reply) = owner.recovered_npc_reply(session).ok_or("recovered NPC reply")?;
    assert_eq!(recovered, id);
    owner.recovered_npc_reply_delivered(session, recovered);
    assert!(reply.lines.iter().any(|line| line.contains(expected_reply)), "{reply:?}");
    Ok(id)
}

/// Take the ordinary loss and authenticated reconnect route before reopening the wire.
async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    supported: &[u32],
) -> TestResult<AdmittedSession> {
    use super::house_transfer_fixtures::RecoverySource;
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::gameplay_transport::connection::{ControlLossResult, ResumeAttempt};
    let nonce = u8::try_from(lost.continuity.connection_generation + 120)?;
    let token = RecoverySource::token(nonce)?;
    assert_eq!(
        owner
            .lose_control(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
            last_applied_server_sequence: lost.continuity.server_sequence,
            supported_capabilities: supported,
        })
        .await
        .map_err(debug)?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    Ok(resumed)
}

fn scenario(refusals: bool, reconnect: bool) -> TestResult {
    run(async |admin| {
        super::reset();
        let h =
            Harness::create_with_admission_seed(admin, "noble_armor_earned", false, false).await?;
        let recovery = if reconnect {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active content")?;
        let native = generation.native_gameplay().ok_or("native content")?;
        let world = crypt(native)?;
        let room = activation.qualified_room().clone();
        let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            (i32::from(START.x), i32::from(START.y), 8),
        );
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut admitted = deps.admitted;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: i32::from(START.x),
                    y: i32::from(START.y),
                    floor: 8,
                },
            )
            .map_err(debug)?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(world.frame_binding_digest(world_id).as_slice()).execute(&h.pool).await?;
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
        // The reconnect closes the paid conversation, so that variant pays for the quiz twice.
        let platinum = if reconnect { 19 } else { 9 };
        let mut entries = vec![("oteryn:item.tibia.i3035", platinum)];
        if refusals {
            let bag = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            };
            let capacity =
                crate::gameplay_transport::item_ref_admission::generation_item_facts(native, &bag)
                    .map_err(debug)?
                    .container_capacity
                    .ok_or("backpack capacity")?;
            entries.resize(usize::try_from(capacity)?, ("oteryn:item.tibia.i3385", 1));
        }
        super::item_look_fixtures::seed_main_backpack(&h, &entries).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        if !refusals {
            seed_wallet(&h).await?;
        }
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
            super::track(&owner, &deps)?;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                if reconnect { RESUME_CAPABILITIES } else { &[4, 6, 11, 15, 18] },
            )
            .ok_or("item USE capabilities")?;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        if refusals {
            deps.initialize(&owner).await;
        } else {
            enter_at_level_35(&owner, &admitted, &authority).await?;
        }
        let [npc] = super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &admitted,
            [NPC],
            Some([(-1, 0)]),
        )
        .await?;
        let mut command = 1000;
        let mut say = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                             input,
                             expected: &str|
               -> TestResult {
            command += 1;
            let lines = talk(owner, &admitted, npc, command, input).await?;
            assert!(
                lines.iter().any(|line| line.contains(expected)),
                "{input}: {lines:?}"
            );
            Ok(())
        };
        say(&mut owner, "hi", "Why are you disturbing me?").await?;
        say(&mut owner, "key", "Would you like me to test you?").await?;
        say(&mut owner, "yes", "Are you willing to pay 1000 gold coins").await?;
        assert_eq!(
            payment(&h).await?,
            (0, platinum, if refusals { 0 } else { 150 })
        );
        if refusals {
            // Missing payment refuses the command with the source line and closes the offer.
            let refusal = talk_expecting(
                &mut owner,
                &admitted,
                npc,
                1050,
                "yes",
                NpcIntentDisposition::Rejected,
            )
            .await?;
            assert_eq!(refusal, ["You don't have enough money"]);
            assert_eq!(payment(&h).await?, (0, 9, 0));
            assert_eq!(
                owner
                    .states
                    .npc_conversations
                    .fixture_quest_topic(admitted.game_session_id)?,
                0
            );
            // Adjust the same seeded coin stack without opening a new backpack slot.
            let mut fixture = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *fixture)
                .await?;
            sqlx::query("UPDATE game_item_instances SET quantity=11 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *fixture).await?;
            fixture.commit().await?;
            say(&mut owner, "key", "Would you like me to test you?").await?;
            say(&mut owner, "yes", "Are you willing to pay 1000 gold coins").await?;
        }
        let pay_id = if reconnect {
            recover_skjaar_ack(&mut owner, &mut admitted, npc, "Dago's favourite pet").await?
        } else {
            say(&mut owner, "yes", "Dago's favourite pet").await?;
            command
        };
        let mut paid = if refusals {
            (1, 1, 0)
        } else if reconnect {
            (1, 9, 150)
        } else {
            (1, 0, 50)
        };
        assert_eq!(payment(&h).await?, paid);
        let atomic_donation: bool = sqlx::query_scalar(
            "SELECT q.created_xact_id=f.created_xact_id
                    AND q.committed_character_revision=f.committed_character_revision
             FROM game_character_quest_receipts q
             JOIN game_quest_reward_fees f USING(character_id,cause_id,cause_ordinal,transition_key)
             WHERE q.character_id=encode($1,'hex')::uuid AND q.cause_id=encode($2,'hex')::uuid
               AND q.cause_ordinal=$3::text::numeric
               AND q.transition_key=$4",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(pay_id.to_string())
        .bind(DONATION)
        .fetch_one(&h.pool)
        .await?;
        assert!(atomic_donation, "the quiz response requires an atomic paid receipt");
        let dialogue_id = if reconnect {
            // NPC-0: a reconnect closes the conversation. The payment stays, its question does not,
            // so the answer finds no conversation and a new greeting starts the quiz again.
            let restart = 2000;
            let _ = talk_expecting(
                &mut owner,
                &admitted,
                npc,
                restart,
                "spider",
                NpcIntentDisposition::NoConversation,
            )
            .await?;
            for (offset, input, expected) in [
                (1, "hi", "Why are you disturbing me?"),
                (2, "key", "Would you like me to test you?"),
                (3, "yes", "Are you willing to pay 1000 gold coins"),
                (4, "yes", "Dago's favourite pet"),
            ] {
                let lines = talk(&mut owner, &admitted, npc, restart + offset, input).await?;
                assert!(
                    lines.iter().any(|line| line.contains(expected)),
                    "{input}: {lines:?}"
                );
            }
            paid = (2, 0, 50);
            assert_eq!(payment(&h).await?, paid);
            restart + 4
        } else {
            pay_id
        };
        let answer = talk(&mut owner, &admitted, npc, dialogue_id + 1, "spider").await?;
        assert!(answer.iter().all(|line| !line.contains("how many fingers")));
        assert_eq!(
            owner
                .states
                .npc_conversations
                .fixture_quest_topic(admitted.game_session_id)?,
            3
        );
        for (offset, input, expected) in [
            (2, "redips", "how many fingers"),
            (3, "7", "colour of the deamons"),
            (4, "black", "Do you want the key"),
        ] {
            let lines = talk(&mut owner, &admitted, npc, dialogue_id + offset, input).await?;
            assert!(
                lines.iter().any(|line| line.contains(expected)),
                "{lines:?}"
            );
        }
        let granted = if refusals {
            NpcIntentDisposition::Rejected
        } else {
            NpcIntentDisposition::Ok
        };
        let grant_id = if reconnect {
            recover_skjaar_ack(&mut owner, &mut admitted, npc, "Here you are").await?
        } else {
            let grant_id = dialogue_id + 5;
            let lines =
                talk_expecting(&mut owner, &admitted, npc, grant_id, "yes", granted).await?;
            assert_eq!(lines.iter().any(|line| line == "Here you are"), !refusals);
            grant_id
        };
        // Crystal skjaar.lua:78-83 leaves the topic open and hands over another key. The reconnect
        // closed that topic with its conversation.
        let again = if reconnect {
            NpcIntentDisposition::NoConversation
        } else {
            granted
        };
        let _ = talk_expecting(&mut owner, &admitted, npc, dialogue_id + 6, "yes", again).await?;
        for (id, key, expected) in [(pay_id, DONATION, true), (grant_id, KEY, !refusals)] {
            let receipt = h
                .root
                .reconcile_character_quest_transition(
                    &authority,
                    fence.character_id,
                    QuestTransitionRequest {
                        transition_key: key.into(),
                        cause: QuestCause::Command(CommandRef::new(
                            admitted.game_session_id,
                            CommandId::new(id).map_err(debug)?,
                        )),
                    },
                )
                .await
                .map_err(debug)?;
            assert_eq!(receipt.is_some(), expected, "{key}");
        }
        assert_eq!(payment(&h).await?, paid);
        // The reconnect variant holds a newer connection generation than the first fence.
        let current = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "current fence")?
            .ok_or("current fence")?
            .item_fence();
        let carried = h
            .root
            .read_item_use_inventory(&authority, &h.node, current)
            .await
            .map_err(debug)?;
        if refusals {
            assert!(carried.keys.is_empty());
        } else {
            let keys: Vec<_> = carried.keys.iter().map(|&(_, number)| number).collect();
            assert_eq!(keys, vec![3142; if reconnect { 1 } else { 2 }]);
            enter_and_claim(&mut owner, &mut admitted, native).await?;
            let rewards: Vec<(String, i64)> = sqlx::query_as("SELECT definition_production_key,quantity FROM game_item_instances WHERE definition_production_key IN ('oteryn:item.tibia.i3380','oteryn:item.tibia.i3385') AND lifecycle=1 ORDER BY definition_production_key")
                .fetch_all(&h.pool).await?;
            assert_eq!(
                rewards,
                [
                    ("oteryn:item.tibia.i3380".into(), 1),
                    ("oteryn:item.tibia.i3385".into(), 1)
                ]
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn payment(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_item_fee_burns WHERE purchase_service_key='oteryn:quest-reward/skjaar-quiz-donation' AND fee_gold_units=1000), (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3035' AND lifecycle=1), (SELECT coalesce(sum(balance),0)::bigint FROM game_account_bank_balances)")
        .fetch_one(&h.pool).await?)
}

async fn seed_wallet(h: &Harness) -> TestResult {
    // Retain a historical deposit prefix. The quiz must use the live BURN and bank debit owners.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_account_bank_operations
           (operation_occurrence_id,transaction_id,event_id,kind,request_binding,
            acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,
            amount,outcome,occurred_at,envelope_sha256,committed_at,
            planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('seed'),
            encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,1,
            150,0,1,sha256('seed'),0,encode($8,'hex')::uuid,encode($9,'hex')::uuid,encode($10,'hex')::uuid)",
    ).bind(id(230).as_slice()).bind(id(231).as_slice()).bind(id(232).as_slice())
     .bind(id(41).as_slice()).bind(id(40).as_slice()).bind(id(42).as_slice())
     .bind(id(43).as_slice()).bind(id(233).as_slice()).bind(id(234).as_slice())
     .bind(id(70).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_account_bank_entries
           (entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
                encode($4,'hex')::uuid,1,150,0,150,encode($5,'hex')::uuid)",
    ).bind(id(236).as_slice()).bind(id(231).as_slice()).bind(id(40).as_slice())
     .bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,150,encode($3,'hex')::uuid)",
    )
    .bind(id(40).as_slice())
    .bind(id(42).as_slice())
    .bind(id(236).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The crypt gate needs level 35. The live projection keeps the level of the actor's first
/// `initialize`, so the level is earned before the actor becomes playable.
async fn enter_at_level_35(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, 35).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                actor,
                admitted.game_session_id,
                crate::spell::cast::CharacterCastFacts {
                    level: 35,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                // Harmony and forced Serene are Monk state; the Druid loads none.
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("level 35 projection")?;
    }
    Ok(())
}

async fn enter_and_claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    assert_eq!(
        use_object(owner, admitted, GATE).await?,
        UseDisposition::Committed
    );
    walk_to(
        owner,
        admitted,
        TilePos {
            x: DOOR.x,
            y: DOOR.y - 1,
            floor: DOOR.floor,
        },
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, DOOR).await?,
        UseDisposition::Locked
    );
    let target = object(owner, DOOR)?;
    let reference = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i2970", "definition-r1"))
        .ok_or("earned steel key definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, result, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    assert!(!owner.bundle_map().ok_or("map")?.facts.doors().blocks(DOOR));
    for chest in [ARMOR, HELMET] {
        walk_to(
            owner,
            admitted,
            TilePos {
                y: chest.y - 1,
                ..chest
            },
        )
        .await?;
        assert_eq!(
            use_object(owner, admitted, chest).await?,
            UseDisposition::Committed
        );
        // The second use waits out the shared world-action cooldown.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN)
            .ok_or("chest replay clock")?;
        assert_eq!(
            use_object(owner, admitted, chest).await?,
            UseDisposition::NothingToUse
        );
    }
    Ok(())
}

async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: TilePos,
) -> TestResult {
    super::desert_earned_route_fixtures::walk_to(
        owner,
        admitted,
        oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        },
    )
    .await?;
    Ok(())
}

fn object(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    tile: TilePos,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("crypt map")?;
    let key = crate::map::view::placement_key(tile, 1).ok_or("crypt placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn use_object(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tile: TilePos,
) -> TestResult<UseDisposition> {
    let command = admitted.continuity.next_command_id;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(&object(owner, tile)?)
        .map_err(debug)?;
    let reply = wire(owner, admitted, command, 2, payload).await?;
    oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)
}

fn crypt(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    let index = native.item_index().ok_or("item index")?;
    data.manifest.palette.truncate(1);
    for appearance in [6264, 6248, 2472] {
        let key = format!("oteryn:item.tibia.i{appearance}");
        let reference = index
            .definition_ref("Item", &key, "definition-r1")
            .ok_or("source map item")?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key,
            family: bundle::Family::Item,
            id: reference.get() - 1,
            terrain: None,
        });
    }
    data.manifest.world = bundle::Extent {
        min_x: START.x - 1,
        min_y: START.y,
        max_x: HELMET.x + 1,
        max_y: HELMET.y + 1,
        floors: vec![-8],
    };
    let mut sectors = std::collections::BTreeMap::<_, Vec<_>>::new();
    // Keep a single approach through both source doors and a corridor to the two chests.
    let route = [
        (START.x - 1, START.y),
        (START.x, START.y),
        (GATE.x, GATE.y),
        (GATE.x, GATE.y + 1),
        (GATE.x + 1, GATE.y + 1),
    ]
    .into_iter()
    .chain((DOOR.y - 1..=ARMOR.y - 1).map(|y| (DOOR.x, y)))
    .chain((ARMOR.x..=HELMET.x).map(|x| (x, ARMOR.y - 1)))
    .chain([(ARMOR.x, ARMOR.y), (HELMET.x, HELMET.y)]);
    for (x, y) in route {
        let tile = TilePos { x, y, floor: -8 };
        let mut items = vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: Default::default(),
        }];
        // Crystal door_level.lua:65-74, door_key.lua:202-205 and chest.lua:1603-1617.
        let binding = match tile {
            GATE => Some((1, None, Some(1035))),
            DOOR => Some((2, None, Some(3142))),
            ARMOR => Some((3, Some(6132), None)),
            HELMET => Some((3, Some(6133), None)),
            _ => None,
        };
        if let Some((palette, unique, action)) = binding {
            items.push(sector::Item {
                palette,
                depth: 0,
                attrs: sector::Attrs {
                    unique,
                    action,
                    ..Default::default()
                },
            });
        }
        sectors
            .entry((x / 32, y / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: Vec::new(),
                items,
            });
    }
    let sectors: Vec<_> = sectors
        .into_iter()
        .map(|((sx, sy), mut tiles)| {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            bundle::Sector {
                floor: -8,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: START,
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            use crate::content::{ReferenceItemField, ReferenceItemType};
            let policy = native.item_policy(key, "definition-r1")?.record();
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: false,
                door: matches!(&policy.semantics.classification, ReferenceItemField::Known(c)
                    if c.item_type == ReferenceItemField::Known(ReferenceItemType::Door)),
            })
        },
    )
    .map_err(debug)
}
