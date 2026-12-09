//! Sleeping Dragon refusals and atomic Wayfarer completion through the NPC owner.

use super::super::classic_quests_fixtures::{progress, talk};
use super::super::fixture::{Harness, debug, id, xp_request};
use super::super::item_look_fixtures::read_frame;
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::questpc8_wrath_source_dragon;
use super::super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, MessageType, NodeId, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader, wrath_sleeping_dragon as quest};
use oteryn_protocol_oteryn::achievement_notices::{
    CAPABILITY_ACHIEVEMENT_NOTICES_V1, STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
    decode_achievement_earned,
};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
    STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation, decode_npc_intent_result,
    encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[test]
fn f_p11_sleeping_dragon_refuses_ineligible_dreams_and_rolls_back_failed_wayfarer_insert()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        super::super::reset();
        let h = Harness::create_with_admission_seed(admin, "p11_wayfarer_refusals", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (content, activation_pin) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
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
        let generation = content.active().ok_or("active content")?;
        let world = questpc8_wrath_source_dragon::world()?;
        let cells = world
            .movement_cells(activation_pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (33243, 31214, 10),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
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
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), deps.admitted.game_session_id);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
        owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
        seed_revision(&owner, &admitted).await?;
        owner.admit_quest_session(&admitted).await;
        let dragon = questpc8_wrath_source_dragon::install(&owner, &admitted).await?;
        let dialogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../../content/dialogues/quests-2/wrath-sleeping-dragon.json"
        ))?;
        let opening = dialogue["entry_keyword"].as_str().ok_or("opening word")?;

        // Crystal 201189f8 data-global/npc/a_sleeping_dragon.lua:67-85
        // requires both Questline 27 and the interdimensional potion.
        for (command, questline, potion) in [(100, 26, 1), (110, 27, 0)] {
            set_prerequisites(&h, &owner, &admitted, questline, potion).await?;
            assert_eq!(
                talk(&mut owner, &admitted, dragon, command + 1, "hi")
                    .await?
                    .len(),
                1
            );
            assert!(
                talk(&mut owner, &admitted, dragon, command + 2, opening)
                    .await?
                    .is_empty()
            );
            assert!(
                talk(&mut owner, &admitted, dragon, command + 3, "use mirror")
                    .await?
                    .is_empty()
            );
            assert_eq!(counts(&h).await?, (0, 0, 0));
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
                questline
            );
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::MISSION).await?,
                1
            );
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::POTION).await?,
                potion
            );
            // End this conversation so the next eligibility case gets a fresh greeting.
            assert_eq!(
                talk(&mut owner, &admitted, dragon, command + 4, "bye").await?,
                ["Good bye, Dream walker."]
            );
        }

        set_prerequisites(&h, &owner, &admitted, 27, 1).await?;
        assert_eq!(
            talk(&mut owner, &admitted, dragon, 121, "hi").await?.len(),
            1
        );
        let entry = talk(&mut owner, &admitted, dragon, 122, opening).await?;
        assert_eq!(serde_json::to_value(entry)?, dialogue["entry_messages"]);
        let steps = dialogue["steps"].as_array().ok_or("dream steps")?;
        let (last, preceding) = steps.split_last().ok_or("dream finale")?;
        for (index, step) in preceding.iter().enumerate() {
            let lines = talk(
                &mut owner,
                &admitted,
                dragon,
                130 + u64::try_from(index)?,
                step["keyword"].as_str().ok_or("dream word")?,
            )
            .await?;
            assert_eq!(serde_json::to_value(lines)?, step["messages"]);
        }
        let finale = last["keyword"].as_str().ok_or("final dream word")?;
        sqlx::raw_sql(
            "CREATE FUNCTION p11_reject_award() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'P11 award rollback probe'; END $$;
             CREATE TRIGGER p11_reject_award BEFORE INSERT ON game_account_achievements
             FOR EACH ROW EXECUTE FUNCTION p11_reject_award()",
        )
        .execute(&h.pool)
        .await?;
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 170,
            item_fence: admitted.item_fence,
        };
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("NPC clock")?;
        let failed = owner
            .npc_talk(
                deps.actor,
                command,
                NpcTalkIntent {
                    npc_actor: dragon,
                    text: finale.into(),
                },
            )
            .await;
        assert_eq!(failed.disposition, NpcIntentDisposition::Rejected);
        assert!(failed.conversation.is_none());
        assert_eq!(counts(&h).await?, (0, 0, 0));
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
            27
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::MISSION).await?,
            1
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::POTION).await?,
            1
        );
        sqlx::raw_sql(
            "DROP TRIGGER p11_reject_award ON game_account_achievements;
             DROP FUNCTION p11_reject_award()",
        )
        .execute(&h.pool)
        .await?;
        if failed.unknown {
            let result = owner
                .resume_npc_bank(deps.actor, command)
                .await
                .ok_or("rollback reconciliation")?;
            assert!(!result.unknown);
            assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
            assert!(result.conversation.is_none());
        }
        complete_on_wire(&mut owner, admitted, dragon, finale, &last["messages"]).await?;
        assert_eq!(counts(&h).await?, (1, 1, 1));
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
            28
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::MISSION).await?,
            2
        );
        let award = owner
            .observe_achievement_notice_facts(admitted)
            .await
            .ok_or("Wayfarer observation")?;
        assert_eq!(
            (award.watermark.fact_count, award.watermark.total_points),
            (1, 3)
        );
        let facts = award.facts.ok_or("complete achievement facts")?;
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].key, "oteryn:achievement/wayfarer");
        for id in [admitted.continuity.next_command_id, 172] {
            talk(&mut owner, &admitted, dragon, id, finale).await?;
            assert_eq!(counts(&h).await?, (1, 1, 1));
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_p11_sleeping_dragon_refuses_ineligible_dreams_and_rolls_back_failed_wayfarer_insert"
        );
        Ok(())
    })
}

async fn seed_revision(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            xp_request(89)?,
            None,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, ExperienceCommitOutcome::Committed(_)),
        "{outcome:?}"
    );
    Ok(())
}

async fn set_prerequisites(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    questline: i64,
    potion: i64,
) -> TestResult {
    // Seed only predecessor tracks. The actual finale and award must use the live writer.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (track, value) in [
        (quest::QUESTLINE, questline),
        (quest::MISSION, 1),
        (quest::POTION, potion),
    ] {
        let changed = sqlx::query(
            "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
             SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
             WHERE character_id=encode($1,'hex')::uuid
             ON CONFLICT(character_id,track_key) DO UPDATE
             SET value=EXCLUDED.value, committed_character_revision=EXCLUDED.committed_character_revision",
        ).bind(id(41).as_slice()).bind(track).bind(quest::QUEST).bind(value)
            .execute(&mut *tx).await?;
        assert_eq!(changed.rows_affected(), 1);
    }
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/wayfarer'),
                (SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key = 'oteryn:achievement/wayfarer'),
                (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key = $1)"
    ).bind(quest::COMPLETE).fetch_one(&h.pool).await?)
}

async fn complete_on_wire(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    dragon: EntityRef,
    finale: &str,
    expected_lines: &serde_json::Value,
) -> TestResult {
    // Setup dialogue was read directly from the NPC owner outside the connection.
    while let Some((id, _)) = owner.recovered_npc_reply(admitted.game_session_id) {
        owner.recovered_npc_reply_delivered(admitted.game_session_id, id);
    }
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_ACHIEVEMENT_NOTICES_V1],
    )
    .ok_or("NPC and achievement capability selection")?;
    admitted.continuity.achievement_notice_revision = Some(0);
    owner.states.command_ingress.admit(admitted.game_session_id);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("NPC clock")?;
    let payload = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: dragon,
        text: finale.into(),
    })
    .map_err(debug)?;
    let id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = tokio::time::timeout(
        Duration::from_secs(15),
        Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)),
    )
    .await?;
    drop(server);
    let mut disposition = None;
    let mut finish_lines = Vec::new();
    let mut awards = Vec::new();
    while let Ok(frame) = read_frame(&mut client).await {
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, id);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert!(
                    disposition
                        .replace(decode_npc_intent_result(reply.payload).map_err(debug)?)
                        .is_none()
                );
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                    finish_lines
                        .extend(decode_npc_conversation(delta.payload).map_err(debug)?.lines);
                } else if delta.domain_id == STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES {
                    let award = decode_achievement_earned(delta.payload).map_err(debug)?;
                    awards.push((
                        award.name,
                        award.watermark.fact_count,
                        award.watermark.total_points,
                    ));
                }
            }
            _ => {}
        }
    }
    assert_eq!(disposition, Some(NpcIntentDisposition::Ok), "{end:?}");
    assert_eq!(&serde_json::to_value(finish_lines)?, expected_lines);
    assert_eq!(awards, [("Wayfarer".into(), 1, 3)]);
    Ok(())
}
