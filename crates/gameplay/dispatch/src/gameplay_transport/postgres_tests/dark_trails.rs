//! QC-DT: actual NPC dispatch and the existing fenced QuestState writer.
use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt, UseCommand,
};
use oteryn_gameplay_quests::quest::{
    dark_trails as quest,
    log::{QuestJournal, QuestLogCatalogue, QuestLogContent, QuestLogKind, QuestLogMission, QuestLogQuest},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::zones_nologout::{CAPABILITY_ZONES_NOLOGOUT_V1, ServerMessage};

#[test]
fn dark_trails_npc_flow_commits_once_and_fences_conversation_topics() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dark-trails-npc", || scenario(false))
}

#[test]
fn dark_trails_lost_ack_recovers_before_resume_admission() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dark-trails-resume", || scenario(true))
}

fn scenario(reconnect: bool) -> TestResult {
    let trigger = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("behemoth"))
        .ok_or("terrain fixture")?;
    let world = super::quest_world_callbacks_fixtures::world(&callback, trigger)?;
    let local = super::quest_world_callbacks_fixtures::local;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "quest_world_callbacks", false, false)
            .await?;
        let recovery = if reconnect {
            let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(recovery)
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
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            (
                i32::from(trigger.x) - 1,
                i32::from(trigger.y),
                -i16::from(trigger.floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let origin = local(Position {
            x: trigger.x - 1,
            ..trigger
        });
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let mission01 = format!("{}mission01", quest::TRACK_PREFIX);
        let mission02 = format!("{}mission02", quest::TRACK_PREFIX);
        let journal = QuestLogCatalogue::new(
            lowered.catalogue(),
            vec![QuestLogQuest {
                key: quest::QUEST.into(),
                title: "Dark Trails".into(),
                kind: QuestLogKind::Storyline,
                shown_in_quest_log: true,
                start: Some((mission01.clone(), 1)),
                hide_when_completed: false,
                missions: [("Assistance", &mission01), ("Investigation", &mission02)]
                    .into_iter()
                    .map(|(name, track)| QuestLogMission {
                        name: name.into(),
                        track: track.clone(),
                        start_value: 1,
                        end_value: 2,
                        journal: QuestJournal::None,
                    })
                    .collect(),
            }],
        ).map_err(debug)?;
        owner.quest_log_content = QuestLogLines::new(QuestLogContent::new(journal, vec![]));
        owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
        let mut admitted = deps.admitted;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[16, CAPABILITY_ZONES_NOLOGOUT_V1],
        ).ok_or("quest notice capabilities")?;
        assert!(owner.server_messages_joined(admitted));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
        let native = generation.native_gameplay().ok_or("native")?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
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
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &template,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;

        let [ezebeth, beggar, rapanaio] = install(
            &owner,
            &admitted,
            [
                "oteryn:npc.ezebeth",
                "oteryn:npc.a_beggar",
                "oteryn:npc.rapanaio",
            ],
        )
        .await?;
        owner.states.chat.admit(
            admitted.game_session_id,
            "[|PLAYERNAME|] ${name} %s",
            owner.owner_now(),
        );
        owner.states.chat.set_npc_service(admitted.game_session_id);
        talk(&mut owner, &admitted, ezebeth, 3000, "hi").await?;
        talk(&mut owner, &admitted, ezebeth, 3001, "strange").await?;
        talk(&mut owner, &admitted, ezebeth, 3002, "mission").await?;
        talk(&mut owner, &admitted, ezebeth, 3003, "assistance").await?;
        // Moving to another NPC invalidates Ezebeth's held topic.
        talk(&mut owner, &admitted, beggar, 3004, "hi").await?;
        talk(&mut owner, &admitted, ezebeth, 3005, "hi").await?;
        talk(&mut owner, &admitted, ezebeth, 3006, "strange").await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key LIKE 'oteryn:quest-transition/dark-trails/%'")
            .fetch_one(&h.pool).await?;
        assert_eq!(count, 0, "no mutation without the current source topics");
        talk(&mut owner, &admitted, ezebeth, 3007, "mission").await?;
        talk(&mut owner, &admitted, ezebeth, 3008, "assistance").await?;
        let mut stale = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?
            .item_fence();
        stale.character_lease_generation += 1;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let refused = owner
            .npc_talk(
                admitted.runtime_actor.ok_or("actor")?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 3009,
                    item_fence: Some(stale),
                },
                NpcTalkIntent {
                    npc_actor: ezebeth,
                    text: "strange".into(),
                },
            )
            .await;
        assert_eq!(refused.disposition, NpcIntentDisposition::Rejected);
        let original = if reconnect { admitted.continuity.next_command_id } else { 3010 };
        owner
            .states
            .npc_conversations
            .fixture_interrupt_quest_dialogue_commit(admitted.game_session_id, original)?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: original,
            item_fence: Some(fence.item_fence()),
        };
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let actor = admitted.runtime_actor.ok_or("actor")?;
        let ingress = &owner.states.command_ingress;
        let command_stream = if reconnect {
            use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
            ingress.admit(admitted.game_session_id);
            let mut stream = SessionCommandStream::open(Some(ingress), &admitted).ok_or("original stream")?;
            assert!(matches!(
                stream.begin(original, admitted.continuity.connection_generation, admitted.continuity.server_sequence, false).map_err(debug)?,
                CommandAction::Execute
            ));
            Some(stream)
        } else {
            None
        };
        let lost = owner
            .npc_talk(
                actor,
                command,
                NpcTalkIntent {
                    npc_actor: ezebeth,
                    text: "strange".into(),
                },
            )
            .await;
        assert!(lost.unknown && lost.conversation.is_none());
        drop(command_stream);
        let premature_notice = owner.take_server_notice(admitted).map(|notice| notice.message);
        if reconnect {
            assert_eq!(premature_notice, None);
            owner.server_messages_left(admitted);
            assert_eq!(
                owner.lose_control(admitted, std::time::Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
            let resumed = owner.resume(ResumeAttempt {
                game_session_id: admitted.game_session_id,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[2; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
            }).await.map_err(debug)?;
            assert_eq!(resumed.continuity.connection_generation, 2);
            assert_eq!(resumed.continuity.next_command_id, original + 1);
            assert!(owner.server_messages_joined(resumed));
            assert_eq!(
                owner.take_server_notice(resumed).map(|notice| notice.message),
                Some(ServerMessage::Advance("Your questlog has been updated.".into()))
            );
            assert!(owner.take_server_notice(resumed).is_none());
            return Ok(());
        }
        assert!(
            owner
                .resume_npc_bank(
                    actor,
                    UseCommand {
                        command_id: 3099,
                        ..command
                    }
                )
                .await
                .is_none()
        );
        let replay = owner
            .resume_npc_bank(actor, command)
            .await
            .ok_or("retained source reply")?;
        assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
        assert!(!replay.unknown);
        let book = quest::load()?;
        assert_eq!(
            replay.conversation.ok_or("replay speech")?.lines,
            book.replies["ezebeth-start"].lines
        );
        assert!(owner.resume_npc_bank(actor, command).await.is_none());
        // Model a compatible rollout by retaining an earlier quest pin while the
        // Character progression, writer and journal all use the active content revision.
        let mut save = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *save)
            .await?;
        let character = fence.character_id.as_bytes().as_slice();
        let state = sqlx::query("UPDATE game_character_quest_states SET pinned_content_revision='content-main-era' WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid")
            .bind(quest::QUEST).bind(character).execute(&mut *save).await?;
        let receipt = sqlx::query("UPDATE game_character_quest_receipts SET pinned_content_revision='content-main-era' WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid")
            .bind(quest::QUEST).bind(character).execute(&mut *save).await?;
        assert_eq!(state.rows_affected(), 1);
        assert_eq!(receipt.rows_affected(), 1);
        save.commit().await?;
        assert_eq!(
            progress(&owner, &admitted, &authority, &mission01).await?,
            1
        );
        assert_eq!(
            talk(&mut owner, &admitted, ezebeth, 3011, "bye").await?,
            ["Good bye, [|PLAYERNAME|] ${name} %s."]
        );
        talk(&mut owner, &admitted, beggar, 3012, "hi").await?;
        talk(&mut owner, &admitted, beggar, 3013, "yes").await?;
        talk(&mut owner, &admitted, beggar, 3014, "want").await?;
        let report = talk(&mut owner, &admitted, beggar, 3015, "yes").await?;
        assert_eq!(report, book.replies["beggar-report"].lines);
        assert_eq!(
            progress(&owner, &admitted, &authority, &mission01).await?,
            2
        );
        assert_eq!(
            progress(
                &owner,
                &admitted,
                &authority,
                &mission02
            )
            .await?,
            1
        );
        talk(&mut owner, &admitted, beggar, 3016, "yes").await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key LIKE 'oteryn:quest-transition/dark-trails/%'")
            .fetch_one(&h.pool).await?;
        assert_eq!(count, 2, "exactly the two source mutations");
        let retained_pin: String = sqlx::query_scalar(
            "SELECT pinned_content_revision FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(quest::transition_key("beggar-report"))
        .fetch_one(&h.pool).await?;
        assert_eq!(retained_pin, "content-main-era");
        let dark_trails = std::iter::from_fn(|| owner.take_server_notice(admitted))
            .map(|notice| notice.message)
            .collect::<Vec<_>>();

        // Rapanaio runs against the production journal and the real dialogue adapter.
        let production = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
        owner.quest_log_content = QuestLogLines::new(production.content);
        talk(&mut owner, &admitted, rapanaio, 3020, "hi").await?;
        talk(&mut owner, &admitted, rapanaio, 3021, "yes").await?;
        talk(&mut owner, &admitted, rapanaio, 3022, "mission").await?;
        for (id, word) in [
            (3023, "fight"),
            (3024, "evil"),
            (3025, "hunt"),
            (3026, "ridicule"),
            (3027, "truth"),
            (3028, "isle of evil"),
            (3029, "yes"),
        ] {
            talk(&mut owner, &admitted, rapanaio, id, word).await?;
        }
        assert_eq!(
            progress(
                &owner,
                &admitted,
                &authority,
                &format!(
                    "{}questline",
                    oteryn_gameplay_quests::quest::isle_of_evil::PREFIX
                )
            )
            .await?,
            1
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key LIKE 'oteryn:quest-transition/isle-of-evil/%'")
            .fetch_one(&h.pool).await?;
        assert_eq!(count, 1);
        let isle = std::iter::from_fn(|| owner.take_server_notice(admitted))
            .map(|notice| notice.message)
            .collect::<Vec<_>>();
        let advance = ServerMessage::Advance("Your questlog has been updated.".into());
        assert_eq!(
            (premature_notice, dark_trails, isle),
            (None, vec![advance.clone(); 2], vec![advance]),
            "publish neither before acknowledgement recovery nor more than once per qualifying frame"
        );
        eprintln!("QUEST_NOTICE_NPC_POSTGRES_COMPLETED");
        Ok(())
    })
}
