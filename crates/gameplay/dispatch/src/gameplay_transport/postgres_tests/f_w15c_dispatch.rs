//! Grizzly Adams conversations against the live dispatcher and character owner.
use std::sync::Arc;

use super::fixture::{Harness, debug, id, run};
use super::grizzly_boss_fixtures::world::{activate, source_rooms};
use super::grizzly_npc_fixtures::{seed, wire};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::rotten_blood_progression_fixtures::place_npc;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, CharacterLease};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::grizzly_adams as quest;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[test]
fn f_w15c_refusals_preserve_character_state_and_explain_the_gate() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w15c-refusals", || {
        scenario(8, Case::Refusals)?;
        scenario(130, Case::Refusals)?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w15c_refusals_preserve_character_state_and_explain_the_gate"
        );
        Ok(())
    })
}

#[test]
fn f_w15c_accepted_hunt_earns_party_kill_credit_xp_and_boss_entitlement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w15c-party-hunt", || {
        scenario(8, Case::Journey)?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w15c_accepted_hunt_earns_party_kill_credit_xp_and_boss_entitlement"
        );
        Ok(())
    })
}

#[test]
fn f_w15c_lost_report_and_paid_boss_ack_recover_once_and_fence_the_old_generation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w15c-lost-ack", || {
        scenario(8, Case::LostAcknowledgment)?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w15c_lost_report_and_paid_boss_ack_recover_once_and_fence_the_old_generation"
        );
        Ok(())
    })
}

enum Case {
    Refusals,
    Journey,
    LostAcknowledgment,
}

fn scenario(level: u32, case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "grizzly_npc_wire", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(case, Case::LostAcknowledgment) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        // The native build formula must be activated under the same content
        // interpretation as the fixture's Character root and progression state.
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active content")?;
        let boss = quest::boss(1).ok_or("Snapper")?;
        let bundle = source_rooms(vec![boss])?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let policy = active
            .native_gameplay()
            .and_then(|native| native.progression())
            .ok_or("native progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let progression =
            crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
        let initial_xp = progression
            .policy
            .thresholds
            .iter()
            .find(|entry| entry.level == level)
            .ok_or("level threshold")?
            .minimum_experience
            .get();
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_progression_state SET level=$2,total_experience=$3,simulation_revision=$4,evidence_revision=$5,declaration_revision=$6,policy_revision=$7,reward_revision=$8 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(i64::from(level)).bind(initial_xp)
            .bind(&progression.context.simulation).bind(&progression.context.evidence)
            .bind(&progression.context.declaration).bind(&progression.policy_revision)
            .bind(&progression.reward_revision).execute(&mut *tx).await?;
        tx.commit().await?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            bundle.map_revision_digest(),
            (
                i32::from(boss.portal.x) - 1,
                i32::from(boss.portal.y),
                i16::from(boss.portal.z),
            ),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            2,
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
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        activate(
            &h,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
        )
        .await?;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        // Use a real durable class for live level refresh, instead of an unrelated
        // process-only cast fixture that cannot be reloaded after quest XP.
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("native training")?;
        assert_eq!(
            formula.content_revision(),
            progression.context.content,
            "native training and XP share the Character's content interpretation"
        );
        let build = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                fence,
                crate::durability::character_build::BuildChangeRequest {
                    occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(
                        id(91),
                    )
                    .map_err(debug)?,
                    cause: crate::durability::character_build::BuildCause::VocationChoice,
                    after: crate::durability::character_build::convert_vocation(
                        formula, &build, "druid",
                    )
                    .map_err(debug)?,
                    before: build,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(|error| format!("Grizzly NPC durable vocation setup: {error:?}"))?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "classed fence")?
            .ok_or("classed fence")?;
        let crate::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
            facts, ..
        } = crate::gameplay_transport::spell_character_facts::load_character_cast_facts(
            &h.root,
            &authority,
            fence.character_id,
        )
        .await
        else {
            return Err("durable Druid facts".into());
        };
        admitted.item_fence = Some(fence.item_fence());
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        deps.actor,
                        admitted.game_session_id,
                        facts,
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
        }
        let npc = place_npc(&owner, deps.actor, admitted.game_session_id, quest::NPC).await?;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[3],
            )
            .ok_or("NPC and journal capabilities")?;
        assert_eq!(admitted.continuity.selected_capabilities.as_slice(), &[3]);
        if !matches!(case, Case::Refusals) {
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
        }
        match case {
            Case::Refusals => {
                check_refusals(&mut owner, &mut admitted, npc, &h, &premium, level).await?
            }
            Case::Journey => party_journey(&mut owner, &mut admitted, npc, &h, &authority).await?,
            Case::LostAcknowledgment => {
                lost_acknowledgments(&mut owner, &mut admitted, npc, &h).await?
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

type ItemFence = crate::durability::item_transfer::CurrentCharacterItemFence;

async fn speak(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    text: &str,
    fence: Option<ItemFence>,
) -> TestResult<(NpcIntentDisposition, Vec<String>)> {
    let command_id = admitted.continuity.next_command_id;
    admitted.continuity.next_command_id += 1;
    let outcome = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("hunter actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: fence,
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
        )
        .await;
    assert!(!outcome.unknown, "{text} must resolve");
    Ok((
        outcome.disposition,
        outcome
            .conversation
            .map(|reply| reply.lines)
            .unwrap_or_default(),
    ))
}

type Snapshot = (i64, i64, Vec<(String, i64)>);

async fn snapshot(h: &Harness) -> TestResult<Snapshot> {
    let experience = sqlx::query_scalar(
        "SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    let receipts = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    let tracks = sqlx::query_as(
        "SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 ORDER BY track_key",
    ).bind(id(41).as_slice()).bind(quest::QUEST).fetch_all(&h.pool).await?;
    Ok((experience, receipts, tracks))
}

async fn check_refusals<'a>(
    owner: &mut ComposedFreshAdmission<'a, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    h: &Harness,
    premium: &'a SpellPremiumCoordinator,
    level: u32,
) -> TestResult {
    use quest::{BOSS_POINTS_STORAGE, KILL_COUNTER_BASE, QUEST_STORAGE_BASE, REPEAT_STORAGE_BASE};
    let fence = admitted.item_fence;
    super::qc_npc_programmes_fixtures::with_wire(owner, admitted, npc, async |conversation| {
        conversation.greet().await?;
        let before = snapshot(h).await?;
        conversation
            .line("crocodiles", "You must join before accepting tasks.")
            .await?;
        assert_eq!(snapshot(h).await?, before);
        conversation
            .line(
                "yes",
                "Welcome to the Paw and Fur - Hunting Elite! Ask me for a task.",
            )
            .await?;
        Ok(())
    })
    .await?;

    if level == 8 {
        let before = snapshot(h).await?;
        let lines = refusal_reply(owner, admitted, npc, &["crocodiles"], false).await?;
        assert_eq!(lines, ["This task requires Premium."]);
        assert_eq!(snapshot(h).await?, before);
    }

    owner.premium_coordinator = Some(premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    let snapper = quest::boss(1).ok_or("Snapper")?;
    type Case<'a> = (&'a str, &'a [(u32, i64)], &'a [&'a str], &'a str);
    let cases: &[Case<'_>] = if level == 8 {
        &[
            (
                "level",
                &[],
                &["ice golems"],
                "That task is outside your level range.",
            ),
            (
                "active task cap",
                &[
                    (QUEST_STORAGE_BASE + 2, 1),
                    (QUEST_STORAGE_BASE + 3, 1),
                    (QUEST_STORAGE_BASE + 4, 1),
                ],
                &["crocodiles"],
                "You already have three active tasks. Complete or cancel one first.",
            ),
            (
                "repeat cap",
                &[
                    (QUEST_STORAGE_BASE + 2, 0),
                    (QUEST_STORAGE_BASE + 3, 0),
                    (QUEST_STORAGE_BASE + 4, 0),
                    (REPEAT_STORAGE_BASE + 1, 3),
                ],
                &["crocodiles"],
                "You have already completed that task the maximum number of times.",
            ),
            (
                "already started",
                &[(REPEAT_STORAGE_BASE + 1, 0), (QUEST_STORAGE_BASE + 1, 1)],
                &["crocodiles"],
                "You have already accepted or completed that task.",
            ),
            (
                "incomplete kills",
                &[(KILL_COUNTER_BASE + 1, 300)],
                &["tasks"],
                "You have not killed enough creatures yet.",
            ),
            (
                "no boss points",
                &[],
                &["bosses", "snapper"],
                "You do not have enough boss points.",
            ),
            (
                "boss already active",
                &[(BOSS_POINTS_STORAGE, 2), (snapper.storage, 1)],
                &["bosses", "snapper"],
                "That boss assignment is already active.",
            ),
        ]
    } else {
        &[(
            "rank",
            &[],
            &["demons"],
            "Your Paw and Fur rank is too low for this task.",
        )]
    };
    for &(label, tracks, words, expected) in cases {
        seed(h, tracks).await?;
        if label == "repeat cap" {
            // Crocodiles is a required hunt of campaign phases 0 and 1, which ignore the
            // repeat cap; the cap applies from phase 2 on.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,2,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision")
                .bind(id(41).as_slice())
                .bind(quest::campaign::PHASE)
                .bind(quest::QUEST)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        if label == "incomplete kills" {
            // Crystal grizzly_adams.lua:560-574 offers new tasks on an ordinary
            // incomplete menu read. Reach the write refusal by changing the count
            // after the owner's ready projection and before it locks the report.
            seed(h, &[(KILL_COUNTER_BASE + 1, 299)]).await?;
        }
        let before = snapshot(h).await?;
        let durable_refusal = matches!(
            label,
            "incomplete kills" | "no boss points" | "boss already active"
        );
        let lines = refusal_reply(owner, admitted, npc, words, durable_refusal).await?;
        assert_eq!(snapshot(h).await?, before, "{label}");
        assert_eq!(lines, [expected], "{label}");
    }
    if level == 8 {
        seed(h, &[(snapper.storage, 3)]).await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        owner
            .states
            .test_owner_time
            .fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
        let before = snapshot(h).await?;
        for word in ["hi", "bosses"] {
            assert_eq!(
                speak(owner, admitted, npc, word, fence).await?.0,
                NpcIntentDisposition::Ok
            );
        }
        let invalid_npc = EntityRef {
            generation: npc.generation + 1,
            ..npc
        };
        let mut stale = fence.ok_or("item fence")?;
        stale.character_lease_generation += 1;
        assert_eq!(
            speak(owner, admitted, npc, "snapper", Some(stale)).await?.0,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(
            speak(owner, admitted, invalid_npc, "snapper", fence)
                .await?
                .0,
            NpcIntentDisposition::Stale
        );
        {
            let map = owner.bundle_map().ok_or("boss map")?;
            let doors = crate::map::floor::BundleDoors(map.facts.doors());
            let actor = admitted.runtime_actor.ok_or("hunter actor")?;
            let mut runtime = owner.runtime.lock().await;
            let position = runtime.read_actor_position(actor).map_err(debug)?;
            let destination = crate::foundation::MovementLocalPosition {
                x: i32::from(snapper.portal.x) + 5,
                ..position.position()
            };
            let proof = crate::map::floor::prepare_quest_callback_teleport(
                &runtime,
                &owner.movement_cells,
                actor,
                admitted.game_session_id,
                position,
                destination,
                false,
                &doors,
            )
            .map_err(debug)?;
            runtime.commit_source_step(proof).map_err(debug)?;
        }
        owner
            .states
            .test_owner_time
            .fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            speak(owner, admitted, npc, "snapper", fence).await?.0,
            NpcIntentDisposition::NotInRange
        );
        assert_eq!(
            snapshot(h).await?,
            before,
            "invalid NPC, range, and fence must leave the spend available"
        );
    }
    Ok(())
}

thread_local! {
    static REFUSAL_REPLY: std::cell::RefCell<(u64, bool, Vec<String>)> = const {
        std::cell::RefCell::new((0, false, Vec::new()))
    };
}

fn observe_refusal_reply(bytes: &[u8]) -> bool {
    if let Ok(frame) = decode_wire_envelope(bytes) {
        REFUSAL_REPLY.with_borrow_mut(|(command, reading, lines)| match frame.message_type() {
            MessageType::CommandResult => {
                *reading = decode_command_result(frame.payload())
                    .is_ok_and(|result| result.command_id == *command);
            }
            MessageType::StateDelta if *reading => {
                if let Ok(delta) = decode_state_delta(frame.payload())
                    && delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION
                    && let Ok(reply) = decode_npc_conversation(delta.payload)
                    && !reply.lines.is_empty()
                {
                    *lines = reply.lines;
                }
            }
            _ => {}
        });
    }
    false
}

async fn refusal_reply(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    words: &[&str],
    rejected: bool,
) -> TestResult<Vec<String>> {
    owner
        .states
        .test_owner_time
        .fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
    let first = admitted.continuity.next_command_id;
    let commands = std::iter::once("hi")
        .chain(words.iter().copied())
        .enumerate()
        .map(|(index, text)| Ok((first + u64::try_from(index)?, text)))
        .collect::<TestResult<Vec<_>>>()?;
    let command = commands.last().ok_or("refusal command")?.0;
    REFUSAL_REPLY.set((command, false, Vec::new()));
    crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE
        .scope(observe_refusal_reply, async {
            if rejected {
                wire::talk_refused(owner, admitted, npc, &commands).await
            } else {
                wire::talk(owner, admitted, npc, &commands).await
            }
        })
        .await?;
    Ok(REFUSAL_REPLY.take().2)
}

async fn party_journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    use crate::durability::character_progression::ExperienceRewardOccurrence;
    use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome};
    use crate::foundation::{PartyMemberSnapshot, PartyPresence, PartySnapshot};

    wire::talk(owner, admitted, npc, &[(1, "hi"), (2, "yes")]).await?;
    wire::talk(
        owner,
        admitted,
        npc,
        &[(3, "hi"), (4, "crocodiles"), (5, "yes")],
    )
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "hunt fence")?
        .ok_or("hunt fence")?;
    let state = h
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        quest::storage_value(state.tracks(), quest::QUEST_STORAGE_BASE + 1),
        1
    );
    assert_eq!(
        quest::storage_value(state.tracks(), quest::KILL_COUNTER_BASE + 1),
        0
    );
    let observed_revision = state.character_revision().ok_or("quest revision")?.get();

    // Install a frozen party predecessor for the authoritative death-credit owner.
    // Joining and accepting the hunt above, and all credit and rewards below, are real writes.
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq,shared_xp_enabled) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,2,true)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_revision,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,1,1,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(90).as_slice()).bind(id(43).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let party = PartySnapshot {
        world: id(42),
        character: id(41),
        party_id: Some(id(90)),
        revision: Some(1),
        leader: Some(id(41)),
        shared_xp_enabled: true,
        members: vec![PartyMemberSnapshot {
            character: id(41),
            invitation_order: 1,
            presence_revision: 1,
            presence: PartyPresence::Channel,
            channel: Some(id(43)),
        }],
        observed_database_micros: 1,
    };
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    // Crystal 201189f8 killing_in_the_name_of.lua:214-230. The Crocodile
    // report threshold is 300 and the task award is 800 XP and one point.
    for index in 1u16..=300 {
        let mut bytes = id(80);
        bytes[14..].copy_from_slice(&index.to_be_bytes());
        let cause = QuestCause::CreatureDeath(
            ExperienceRewardOccurrence::from_bytes(bytes).map_err(debug)?,
        );
        let credit = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_grizzly_kill(
                &h.root,
                authority,
                &h.node,
                fence,
                cause,
                quest::GrizzlyAction::KillCreature {
                    task_id: 1,
                    creature: "crocodile".into(),
                    observed_revision,
                },
                Arc::clone(catalogue),
                party.clone(),
            )
            .await
            .map_err(debug)?;
        assert!(
            matches!(credit, QuestTransitionOutcome::Committed(_)),
            "kill {index}: {credit:?}"
        );
    }

    let before = snapshot(h).await?;
    assert!(
        before
            .2
            .contains(&(quest::storage_track(quest::KILL_COUNTER_BASE + 1), 300))
    );
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    wire::talk(
        owner,
        admitted,
        npc,
        &[(6, "hi"), (7, "tasks"), (7, "tasks")],
    )
    .await?;
    let after = snapshot(h).await?;
    assert_eq!(after.0 - before.0, 800);
    assert_eq!(
        after.1 - before.1,
        1,
        "replaying the report retains one receipt"
    );
    let boss = quest::boss(1).ok_or("Snapper")?;
    for (storage, value) in [
        (quest::POINTS_STORAGE, 1),
        (quest::REPEAT_STORAGE_BASE + 1, 1),
        (quest::QUEST_STORAGE_BASE + 1, 0),
        (boss.storage, 1),
        (boss.kill_storage, 0),
    ] {
        assert!(
            after.2.contains(&(quest::storage_track(storage), value)),
            "storage {storage} must be {value}"
        );
    }
    Ok(())
}

use crate::foundation::MessageType;
use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::npc_service::{
    COMMAND_TYPE_NPC_TALK_INTENT, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
    decode_npc_intent_result, encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

async fn send_talk(
    peer: &mut DuplexStream,
    generation: u64,
    command: u64,
    payload: &[u8],
) -> TestResult {
    write_frame(
        peer,
        &encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                payload,
            },
        )
        .map_err(debug)?,
    )
    .await?;
    Ok(())
}

fn drops_value_ack(frame: &[u8]) -> bool {
    decode_wire_envelope(frame).is_ok_and(|frame| {
        frame.message_type() == MessageType::CommandResult
            && decode_command_result(frame.payload())
                .is_ok_and(|reply| matches!(reply.command_id, 7 | 10))
    })
}

async fn lose_value_ack(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    words: &[&str],
) -> TestResult<(AdmittedSession, Vec<u8>, u64)> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE
            .scope(
                drops_value_ack,
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await;
        drop(server);
        end
    };
    let drive = async {
        let mut applied = loop {
            let frame = read_frame(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break admitted.continuity.server_sequence;
            }
        };
        for (offset, &text) in words.iter().enumerate() {
            let command = admitted.continuity.next_command_id + u64::try_from(offset)?;
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            send_talk(
                &mut peer,
                admitted.continuity.connection_generation,
                command,
                &payload,
            )
            .await?;
            loop {
                let raw = match read_frame(&mut peer).await {
                    Err(error)
                        if offset + 1 == words.len()
                            && error.kind() == std::io::ErrorKind::UnexpectedEof =>
                    {
                        return Ok::<_, Box<dyn std::error::Error>>((payload, applied));
                    }
                    result => result?,
                };
                let frame = decode_wire_envelope(&raw).map_err(debug)?;
                applied = applied.max(frame.server_sequence());
                if frame.message_type() == MessageType::CommandResult {
                    assert_ne!(offset + 1, words.len(), "tail acknowledgment must be lost");
                    let result = decode_command_result(frame.payload()).map_err(debug)?;
                    assert_eq!(
                        (result.command_id, result.status),
                        (command, CommandStatus::Accepted)
                    );
                    break;
                }
            }
        }
        Err("tail was not sent".into())
    };
    let (end, received) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serve, drive),
    )
    .await?;
    let (payload, applied) = received?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost acknowledgment ended with {end:?}").into());
    };
    Ok((lost, payload, applied))
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    payload: &[u8],
    last_applied_server_sequence: u64,
    expected: &str,
) -> TestResult<AdmittedSession> {
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
    use crate::gameplay_transport::connection::{
        ConnectionIdentifiers, ControlLossResult, admit_frame,
    };
    use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};

    struct Transport(AuthenticatedTransportRefV1);
    impl ConnectionIdentifiers for Transport {
        fn game_session_id(&self) -> Option<GameSessionId> {
            None
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            Some(self.0)
        }
    }

    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let nonce = 80 + u8::try_from(lost.continuity.connection_generation)?;
    let token = super::house_transfer_fixtures::RecoverySource::token(nonce)?;
    let request = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence,
        schema_revision: 1,
        client_build_id: "f-w15c",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let transport = Transport(AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?);
    let next = lost.continuity.next_command_id;
    let generation = lost.continuity.connection_generation + 1;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serve = async {
        let resumed = admit_frame(&mut server, &request, owner, &transport)
            .await
            .map_err(debug)?;
        assert_eq!(resumed.continuity.connection_generation, generation);
        assert_eq!(resumed.continuity.next_command_id, next);
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
            return Err(format!("reconnected transport ended with {end:?}").into());
        };
        Ok::<_, Box<dyn std::error::Error>>(current)
    };
    let drive = async {
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            decode_wire_envelope(&frame).map_err(debug)?.message_type(),
            MessageType::ServerResumeAccepted
        );
        loop {
            let frame = read_frame(&mut peer).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        send_talk(&mut peer, generation, next - 1, payload).await?;
        let mut recovered = false;
        loop {
            let frame = read_frame(&mut peer).await?;
            let frame = decode_wire_envelope(&frame).map_err(debug)?;
            if frame.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(frame.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                    let reply = decode_npc_conversation(delta.payload).map_err(debug)?;
                    assert!(reply.open.is_none(), "the old focus stays closed");
                    assert_eq!(reply.lines, [expected]);
                    recovered = true;
                }
            } else if frame.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(
                    (reply.command_id, reply.status),
                    (next - 1, CommandStatus::DuplicateReplay)
                );
                assert_eq!(
                    decode_npc_intent_result(reply.payload).map_err(debug)?,
                    NpcIntentDisposition::Ok
                );
                assert!(recovered, "missing recovered dialogue: {expected}");
                break;
            }
        }
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (resumed, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(serve, drive)
    })
    .await??;
    Ok(resumed)
}

async fn lost_acknowledgments(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    h: &Harness,
) -> TestResult {
    wire::talk(owner, admitted, npc, &[(1, "hi"), (2, "yes")]).await?;
    wire::talk(
        owner,
        admitted,
        npc,
        &[(3, "hi"), (4, "crocodiles"), (5, "yes")],
    )
    .await?;
    seed(h, &[(quest::KILL_COUNTER_BASE + 1, 300)]).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let before = snapshot(h).await?;
    let (lost, payload, applied) = lose_value_ack(owner, *admitted, npc, &["hi", "tasks"]).await?;
    let committed = snapshot(h).await?;
    assert_eq!((committed.0 - before.0, committed.1 - before.1), (800, 1));
    *admitted = reconnect(
        owner,
        lost,
        &payload,
        applied,
        "You have completed Crocodiles. Your rewards are recorded; ask about bosses and new tasks.",
    )
    .await?;
    assert_eq!(snapshot(h).await?, committed);

    let boss = quest::boss(1).ok_or("Snapper")?;
    seed(h, &[(quest::BOSS_POINTS_STORAGE, 2), (boss.storage, 3)]).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let before = snapshot(h).await?;
    let (lost, payload, applied) =
        lose_value_ack(owner, *admitted, npc, &["hi", "bosses", "snapper"]).await?;
    let committed = snapshot(h).await?;
    assert_eq!((committed.0, committed.1 - before.1), (before.0, 1));
    assert!(
        committed
            .2
            .contains(&(quest::storage_track(quest::BOSS_POINTS_STORAGE), 1))
    );
    assert!(
        committed
            .2
            .contains(&(quest::storage_track(boss.storage), 1))
    );
    *admitted = reconnect(
        owner,
        lost,
        &payload,
        applied,
        "Your Snapper assignment is ready. Enter its hideout when you are prepared.",
    )
    .await?;
    assert_eq!(snapshot(h).await?, committed);

    seed(
        h,
        &[
            (quest::QUEST_STORAGE_BASE + 2, 1),
            (quest::KILL_COUNTER_BASE + 2, 300),
        ],
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    let before = snapshot(h).await?;
    let fence = admitted.item_fence;
    assert_eq!(
        speak(owner, admitted, npc, "hi", fence).await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        speak(owner, admitted, npc, "tasks", lost.item_fence)
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(
        snapshot(h).await?,
        before,
        "a report from the old generation cannot earn XP or points"
    );
    Ok(())
}
