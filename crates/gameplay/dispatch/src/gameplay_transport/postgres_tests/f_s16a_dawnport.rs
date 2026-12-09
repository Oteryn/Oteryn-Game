use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::tutorial_vitals_fixture::admit;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelContentPin, MessageType, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
    decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::vocation_choice::DAWNPORT_CHOICE_NPC;
use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition as Reply};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Confirm,
    LostReply,
    Reference(&'static str, crate::spell::Vocation),
    MissingFormula,
    WrongNpc,
    StaleNpc,
    Underlevel,
    MonkRedirect,
    CompetingBuild,
}

#[test]
fn dawnport_wire_confirmation_commits_one_vocation_and_reloads_it() -> TestResult {
    run_case(
        "dawnport_wire_confirmation_commits_one_vocation_and_reloads_it",
        Case::Confirm,
    )
}

#[test]
fn dawnport_lost_confirmation_reply_and_reconnect_cannot_grant_twice() -> TestResult {
    run_case(
        "dawnport_lost_confirmation_reply_and_reconnect_cannot_grant_twice",
        Case::LostReply,
    )
}

#[test]
fn dawnport_oressa_confirms_each_reference_vocation_only_after_a_quote() -> TestResult {
    use crate::spell::Vocation;
    // Oressa's four base topics and level-8 departure:
    // https://tibia.fandom.com/wiki/Oressa
    // https://tibia.fandom.com/wiki/Dawnport
    for (key, vocation) in [
        ("knight", Vocation::Knight),
        ("paladin", Vocation::Paladin),
        ("sorcerer", Vocation::Sorcerer),
        ("druid", Vocation::Druid),
    ] {
        run_case(
            "dawnport_oressa_confirms_each_reference_vocation_only_after_a_quote",
            Case::Reference(key, vocation),
        )?;
    }
    Ok(())
}

#[test]
fn dawnport_oressa_redirects_monk_and_disarms_the_previous_quote() -> TestResult {
    run_case(
        "dawnport_oressa_redirects_monk_and_disarms_the_previous_quote",
        Case::MonkRedirect,
    )
}

#[test]
fn dawnport_confirmation_without_training_formula_refuses_without_grant() -> TestResult {
    run_case(
        "dawnport_confirmation_without_training_formula_refuses_without_grant",
        Case::MissingFormula,
    )
}

#[test]
fn dawnport_confirmation_addressed_to_another_npc_cannot_grant_vocation() -> TestResult {
    run_case(
        "dawnport_confirmation_addressed_to_another_npc_cannot_grant_vocation",
        Case::WrongNpc,
    )
}

#[test]
fn dawnport_confirmation_addressed_to_a_stale_npc_generation_cannot_grant_vocation() -> TestResult {
    run_case(
        "dawnport_confirmation_addressed_to_a_stale_npc_generation_cannot_grant_vocation",
        Case::StaleNpc,
    )
}

#[test]
fn dawnport_confirmation_below_level_eight_refuses_without_grant() -> TestResult {
    run_case(
        "dawnport_confirmation_below_level_eight_refuses_without_grant",
        Case::Underlevel,
    )
}

#[test]
fn dawnport_confirmation_refuses_when_training_advances_the_build_revision() -> TestResult {
    run_case(
        "dawnport_confirmation_refuses_when_training_advances_the_build_revision",
        Case::CompetingBuild,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| scenario(admin, case).await)?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let tag = match case {
        Case::Confirm => "s16a_confirm",
        Case::Reference(key, _) => key,
        Case::LostReply => "s16a_reconnect",
        Case::MissingFormula => "s16a_formula",
        Case::WrongNpc => "s16a_wrong_npc",
        Case::StaleNpc => "s16a_stale_npc",
        Case::Underlevel => "s16a_underlevel",
        Case::MonkRedirect => "s16a_monk_redirect",
        Case::CompetingBuild => "s16a_competing",
    };
    let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
    let recovery = if case == Case::LostReply {
        Some(RecoverySource::start(&h).await?)
    } else {
        None
    };
    let request = if recovery.is_some() {
        prepare_owned_session_request(&h).await?
    } else {
        prepare_current_session(&h).await?
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = Dependencies::new()?.admitted.world_id;
    let (controller, _) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active content")?;
    // Match the existing first-vocation fixture's historical entry room. The
    // training generation is supplied to the vocation owner after first entry.
    let deps = Dependencies::with_content_and_capacity(
        ChannelContentPin::test(world),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        3,
    )?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    Box::pin(owner.admit_progression_session(&mut admitted)).await;
    // Oressa offers passage at level 8. https://tibia.fandom.com/wiki/Oressa
    let progression = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    let entry_fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "entry fence")?
        .ok_or("live entry fence")?;
    let level = if case == Case::Underlevel { 7 } else { 8 };
    let minimum = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("Dawnport level threshold")?
        .minimum_experience;
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let xp = h
        .root
        .commit_character_experience(
            &authority,
            &h.node,
            entry_fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(90)).map_err(debug)?,
                amount: minimum,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(xp, ExperienceCommitOutcome::Committed(receipt) if receipt.level_after == level)
    );
    owner.active_generation = None;
    admit(&owner, &deps, &request).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("live session")?;
    assert!(owner.track_restored(
        session,
        deps.actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("vocationless vitals")?;
        assert_eq!(
            state.character_facts().vocation,
            crate::spell::Vocation::None
        );
        state.restore_saved_vitals(70, 30);
    }
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[wire::CAPABILITY_NPC_SERVICE_V1],
    )
    .ok_or("NPC capability")?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::default()));
    owner
        .states
        .chat
        .admit(session, "Dawnport candidate", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    owner.states.command_ingress.admit(session);
    owner.active_generation = (case != Case::MissingFormula).then_some(active);

    let (npc, other) = {
        let mut runtime = deps.runtime.lock().await;
        let at = runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        let placements = [
            (DAWNPORT_CHOICE_NPC, at.x + 1),
            ("oteryn:npc.sam", at.x + 2),
        ]
        .into_iter()
        .map(|(key, x)| {
            Ok(NpcPlacements {
                key: key.into(),
                placements: vec![NpcPlacement {
                    x: u16::try_from(x)?,
                    y: u16::try_from(at.y)?,
                    floor: -i8::try_from(at.floor)?,
                    direction: MovementFacing::South,
                }],
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
        runtime
            .place_npcs(&NpcPlacementTable { npcs: placements }, |_| true, true)
            .map_err(debug)?;
        let visible = runtime.visible_entities();
        let find = |key| {
            visible
                .npcs
                .iter()
                .find(|placed| runtime.npc_key(placed.actor) == Some(key))
                .map(|placed| EntityRef {
                    identity: placed.actor.placement_identity(),
                    generation: placed.generation,
                })
                .ok_or("placed NPC")
        };
        (find(DAWNPORT_CHOICE_NPC)?, find("oteryn:npc.sam")?)
    };
    let before = h
        .root
        .read_character_build_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildFormula, BuildOccurrence,
        DurableBuildState,
    };
    use crate::gameplay_transport::vocation_choice::{
        RetainedNpcVocation, vocation_choice_request,
    };
    let competing = if case == Case::CompetingBuild {
        // Create a confirmed topic through the real NPC owner, then retain the
        // exact request at the revision the player confirmed.
        owner.active_generation = None;
        for (command_id, text, disposition) in [
            (1, "hi", Reply::Ok),
            (2, "knight", Reply::Ok),
            (3, "yes", Reply::Rejected),
        ] {
            let reply = Box::pin(owner.npc_talk(
                deps.actor,
                crate::gameplay_transport::connection::UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                wire::NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            ))
            .await;
            assert_eq!(reply.disposition, disposition);
        }
        owner.active_generation = Some(active);
        let choice = owner
            .states
            .npc_conversations
            .dawnport_choice(session)
            .ok_or("confirmed vocation topic")?;
        let initial = owner
            .npc_vocation_fence(session)
            .await
            .ok_or("vocation fence")?;
        let formula: &dyn BuildFormula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("active training formula")?;
        let request =
            vocation_choice_request(choice.occurrence, before.clone(), "knight", formula, None)
                .map_err(debug)?;
        assert!(owner.states.npc_conversations.retain_dawnport_choice(
            session,
            choice.occurrence,
            RetainedNpcVocation {
                fence: initial,
                request,
                formula_digest: formula.digest()
            },
        ));
        owner.states.test_owner_time.store(
            owner.owner_now().get() + 1_000_001,
            std::sync::atomic::Ordering::Relaxed,
        );
        Some((initial, formula))
    } else {
        None
    };
    let selected = match case {
        Case::Reference(key, vocation) => (key, vocation),
        _ => ("knight", crate::spell::Vocation::Knight),
    };
    let success = matches!(case, Case::Confirm | Case::Reference(..) | Case::LostReply);
    let items_before = inventory(&h).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let outcome = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        outcome
    };
    let mut expected_build = before.clone();
    let driving = async {
        read_snapshot(&mut client).await?;
        let generation = admitted.continuity.connection_generation;
        if let Some((initial, formula)) = competing {
            let competing_root = h.independent_root()?;
            assert!(competing_root.maintain_ready_once().await?);
            let competing_authority = competing_root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut slot = owner.revision_sequencer.acquire(initial.character_id).await;
            // The confirmation is already on the wire when training takes
            // the next revision. The owner cannot handle it before the slot is released.
            send_talk(&mut client, generation, 1, npc, "yes").await?;
            let mut skills = before.skills();
            skills[0].1 += 1;
            expected_build =
                DurableBuildState::new(before.vocation(), before.magic(), skills).map_err(debug)?;
            let outcome = slot
                .commit_build(
                    &competing_root,
                    &competing_authority,
                    &h.node,
                    initial,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                        cause: BuildCause::Training,
                        before: before.clone(),
                        after: expected_build.clone(),
                        pruned_stance: None,
                    },
                    formula,
                    None,
                )
                .await
                .map_err(debug)?;
            assert!(matches!(outcome, BuildCommitOutcome::Committed(_)));
            drop(slot);
            let (reply, line) = receive_talk(&mut client, 1, npc, true).await?;
            assert_eq!(reply, Reply::Rejected);
            assert_eq!(
                line.as_deref(),
                Some("The choice is still being checked. Please try again.")
            );
            assert!(
                owner
                    .states
                    .npc_conversations
                    .dawnport_choice(session)
                    .ok_or("confirmed topic after the stale write")?
                    .retained
                    .is_none()
            );
            drop(client);
            return Ok(());
        }

        let (result, line) = talk(&mut client, generation, 1, npc, "hi", true).await?;
        assert_eq!(result, Reply::Ok);
        assert_eq!(
            line.as_deref(),
            Some("Welcome. Ask about a vocation when you are ready to choose.")
        );
        let quote_command = if matches!(case, Case::Reference(..)) {
            let (result, line) = talk(&mut client, generation, 2, npc, "yes", true).await?;
            assert_eq!(result, Reply::Rejected);
            assert_eq!(
                line.as_deref(),
                Some("Choose a vocation before confirming.")
            );
            assert_eq!(receipts(&h).await?, 0);
            3
        } else {
            2
        };
        let (result, line) = talk(
            &mut client,
            generation,
            quote_command,
            npc,
            selected.0,
            true,
        )
        .await?;
        assert_eq!(result, Reply::Ok);
        assert_eq!(
            line.ok_or("vocation quote")?,
            format!(
                "Do you wish to become a {}? Say yes to confirm, or no to reconsider.",
                selected.0
            )
        );
        assert_eq!(receipts(&h).await?, 0, "a quote cannot change vocation");
        if case == Case::LostReply {
            send_talk(&mut client, generation, quote_command + 1, npc, "yes").await?;
            while receipts(&h).await? == 0 {
                tokio::task::yield_now().await;
            }
            // Abandon the socket without ever reading the confirmation reply.
            drop(client);
            return Ok(());
        }
        // Oressa's separate Monk path was imported from the dialogue documented in
        // docs/agents/tasks/DAWNPORT-1.md:148-152.
        let confirm_command = if case == Case::MonkRedirect {
            let (result, line) = talk(&mut client, generation, 3, npc, "monk", true).await?;
            assert_eq!(result, Reply::Ok);
            assert_eq!(
                line.as_deref(),
                Some("Monks follow a different path. I cannot confirm that choice here.")
            );
            4
        } else {
            quote_command + 1
        };
        let success_line = format!("Your vocation is now {}.", selected.0);
        let (target, expected, message) = match case {
            Case::Confirm | Case::Reference(..) | Case::LostReply => {
                (npc, Reply::Ok, Some(success_line.as_str()))
            }
            Case::MissingFormula => (
                npc,
                Reply::Rejected,
                Some("Vocation conversion is temporarily unavailable."),
            ),
            Case::WrongNpc => (other, Reply::NoConversation, None),
            Case::StaleNpc => (
                EntityRef {
                    generation: npc.generation + 1,
                    ..npc
                },
                Reply::Stale,
                None,
            ),
            Case::CompetingBuild => return Err("competing build setup missing".into()),
            Case::MonkRedirect => (
                npc,
                Reply::Rejected,
                Some("Choose a vocation before confirming."),
            ),
            Case::Underlevel => (
                npc,
                Reply::Rejected,
                Some("Reach level 8 before making your first vocation choice."),
            ),
        };
        let (result, line) = talk(
            &mut client,
            generation,
            confirm_command,
            target,
            "yes",
            message.is_some(),
        )
        .await?;
        assert_eq!(result, expected);
        assert_eq!(line.as_deref(), message);
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (ended, result) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;

    if let Some(recovery) = &recovery {
        let committed = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(committed.vocation(), "knight");
        let ConnectionEnd::AdmittedThenDisconnected(ended) = ended else {
            return Err(format!("lost reply connection ended with {ended:?}").into());
        };
        assert_eq!(
            owner.lose_control(ended, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(88)?;
        let resumed = owner
            .resume_session(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[88; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        owner.states.test_owner_time.store(
            owner.owner_now().get() + 1_000_001,
            std::sync::atomic::Ordering::Relaxed,
        );
        let (mut stale_server, mut stale_client) = tokio::io::duplex(1 << 20);
        let stale = async {
            let end = serve_admitted(&mut stale_server, admitted, &owner, IDLE_LIVENESS).await;
            drop(stale_server);
            end
        };
        let stale_attempt = async {
            // An old connection can neither resume publication nor submit another yes.
            let _ = send_talk(
                &mut stale_client,
                admitted.continuity.connection_generation,
                4,
                npc,
                "yes",
            )
            .await;
            assert!(read_frame(&mut stale_client).await.is_err());
        };
        tokio::time::timeout(
            Duration::from_secs(10),
            super::fixture::join_two(stale, stale_attempt),
        )
        .await?;

        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let retry = async {
            read_snapshot(&mut client).await?;
            let generation = resumed.continuity.connection_generation;
            let next = resumed.continuity.next_command_id;
            assert_eq!(next, 4);
            send_talk(&mut client, generation, 3, npc, "yes").await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, 3);
                    assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                        Reply::Ok
                    );
                    break;
                }
            }
            assert_eq!(
                talk(&mut client, generation, next, npc, "hi", true)
                    .await?
                    .0,
                Reply::Ok
            );
            assert_eq!(
                talk(&mut client, generation, next + 1, npc, "knight", true)
                    .await?
                    .0,
                Reply::Ok
            );
            let (reply, line) = talk(&mut client, generation, next + 2, npc, "yes", true).await?;
            assert_eq!(reply, Reply::Rejected);
            assert_eq!(
                line.as_deref(),
                Some("Reach level 8 before making your first vocation choice.")
            );
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(
            Duration::from_secs(15),
            super::fixture::join_two(serving, retry),
        )
        .await?;
        result?;
        assert_eq!(
            h.root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            committed
        );
        recovery.stop_peer();
    }
    assert_eq!(receipts(&h).await?, i64::from(success));
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_starter_grants WHERE character_id=encode($1,'hex')::uuid AND template_key LIKE 'oteryn:starter.newhaven.%'")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(grants, 0);
    // Equipment comes from the vocation chests, separate from confirmation.
    // https://tibia.fandom.com/wiki/Dawnport
    assert_eq!(inventory(&h).await?, items_before);
    let restarted = h.independent_root()?;
    assert!(restarted.maintain_ready_once().await?);
    let reopened = restarted
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let after = restarted
        .read_character_build_state(&reopened, fence.character_id)
        .await
        .map_err(debug)?;
    if success {
        let saved = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
            "SELECT health, mana FROM game_character_last_positions
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(saved, (Some(185), Some(90)));
        assert_eq!(after.vocation(), selected.0);
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, deps.actor, session)
            .ok_or("live actor vitals")?;
        assert_eq!(state.character_facts().vocation, selected.1);
        // Level-8 first-vocation pools. https://tibia.fandom.com/wiki/Knight
        let vitals = state.vitals();
        assert_eq!((vitals.health, vitals.mana), (185, 90));
    } else {
        assert_eq!(after, expected_build);
    }
    drop(reopened);
    drop(restarted);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn inventory(h: &Harness) -> TestResult<Vec<(String, String, i64)>> {
    let rows = sqlx::query_as(
        "SELECT item_instance_id::text, definition_production_key, quantity
         FROM game_item_instances ORDER BY item_instance_id LIMIT 100",
    )
    .fetch_all(&h.pool)
    .await?;
    assert!(
        rows.len() < 100,
        "inventory snapshot covers the entire fixture"
    );
    Ok(rows)
}

async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_choice'",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn talk(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    command_id: u64,
    npc_actor: EntityRef,
    text: &str,
    expect_line: bool,
) -> TestResult<(Reply, Option<String>)> {
    send_talk(client, generation, command_id, npc_actor, text).await?;
    receive_talk(client, command_id, npc_actor, expect_line).await
}

async fn receive_talk(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
    npc_actor: EntityRef,
    expect_line: bool,
) -> TestResult<(Reply, Option<String>)> {
    let mut result = None;
    let mut line = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command_id);
                let disposition = wire::decode_npc_intent_result(reply.payload).map_err(debug)?;
                let status = if disposition == Reply::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                assert_eq!(reply.status, status);
                result = Some(disposition);
            }
            MessageType::StateDelta if expect_line => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == wire::STATE_DOMAIN_NPC_CONVERSATION {
                    let conversation =
                        wire::decode_npc_conversation(delta.payload).map_err(debug)?;
                    assert_eq!(
                        conversation.open,
                        Some((npc_actor, wire::NpcConversationState::Open))
                    );
                    assert_eq!(conversation.lines.len(), 1);
                    if std::env::var_os("OTERYN_S16A_CAPTURE").is_some() {
                        eprintln!("S16A_CAPTURE {command_id}: {:?}", delta.payload);
                    }
                    line = conversation.lines.into_iter().next();
                }
            }
            _ => {}
        }
        if let Some(disposition) = result
            && (!expect_line || line.is_some())
        {
            return Ok((disposition, line));
        }
    }
}

async fn read_snapshot(client: &mut tokio::io::DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn send_talk(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    command_id: u64,
    npc_actor: EntityRef,
    text: &str,
) -> TestResult {
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor,
        text: text.into(),
    })
    .map_err(debug)?;
    let request = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &request).await?;
    Ok(())
}
