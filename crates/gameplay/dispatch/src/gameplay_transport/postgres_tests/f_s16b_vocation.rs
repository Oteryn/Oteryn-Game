//! S16b first choice through the admitted wire and Character build owner.
use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::tutorial_vocation::VOCATION_READBACK_PAUSE;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::cyclopedia_character as general;
use oteryn_protocol_oteryn::skill_progress::{
    CAPABILITY_SKILL_PROGRESS_V1, COMMAND_TYPE_SKILL_PROGRESS_QUERY, SkillProgressSnapshot,
};
use oteryn_protocol_oteryn::tutorial_vocation::COMMAND_TYPE_TUTORIAL_VOCATION;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

#[test]
fn vocation_choice_replies_with_the_committed_paladin_build() -> TestResult {
    scenario(
        Case::Choice,
        "vocation_choice_replies_with_the_committed_paladin_build",
    )
}

#[test]
fn unavailable_vocation_formula_leaves_the_build_unpublished() -> TestResult {
    scenario(
        Case::Unavailable,
        "unavailable_vocation_formula_leaves_the_build_unpublished",
    )
}

#[test]
fn live_build_mismatch_leaves_the_durable_build_and_stats_unchanged() -> TestResult {
    scenario(
        Case::MismatchedBuild,
        "live_build_mismatch_leaves_the_durable_build_and_stats_unchanged",
    )
}

#[test]
fn lost_vocation_reply_resumes_the_committed_build_without_another_grant() -> TestResult {
    scenario(
        Case::LostReply,
        "lost_vocation_reply_resumes_the_committed_build_without_another_grant",
    )
}

#[test]
fn native_and_promoted_vocation_stats_match_donor_matrix() -> TestResult {
    scenario(
        Case::Parity,
        "native_and_promoted_vocation_stats_match_donor_matrix",
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Choice,
    Unavailable,
    MismatchedBuild,
    LostReply,
    Parity,
}

fn scenario(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || run_scenario(case, name).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    Ok(())
}

fn run_scenario(case: Case, name: &str) -> TestResult {
    run(async |admin| {
        let h = Harness::create_newhaven(admin, "f_s16b").await?;
        let recovery = RecoverySource::start(&h).await?;
        let request = prepare_owned_session_request(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed::production_generation_with_pin(world, "content-1")?;
        publish_native_activation(&h, &pin).await?;
        let active = controller.active().ok_or("active")?;
        native_asset_revisions(&h, active).await?;
        let room = pin.qualified_room().clone();
        // The native test scene is small; use the accepted Newhaven entry start,
        // as the existing Corruptor qualification does, for this owner fixture.
        let channel_pin = crate::foundation::ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (32534, 32513, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.evidence = &recovery.evidence;
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        seed_trained_vocationless_build(&h, &owner, admitted.game_session_id, case == Case::Parity)
            .await?;
        admit(&owner, &deps, &request).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        const OFFERS: &[OfferedCapability] = &[
            OfferedCapability {
                id: 4,
                requires: &[6],
            },
            OfferedCapability {
                id: 6,
                requires: &[],
            },
            OfferedCapability {
                id: 31,
                requires: &[],
            },
            OfferedCapability {
                id: 504,
                requires: &[31],
            },
            OfferedCapability {
                id: general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                requires: &[],
            },
            OfferedCapability {
                id: general::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
                requires: &[general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
            },
            OfferedCapability {
                id: 508,
                requires: &[4, 6],
            },
            OfferedCapability {
                id: CAPABILITY_SKILL_PROGRESS_V1,
                requires: &[],
            },
        ];
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            OFFERS,
            &[
                4,
                6,
                31,
                504,
                508,
                CAPABILITY_SKILL_PROGRESS_V1,
                general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                general::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
            ],
        )
        .ok_or("select vocation and stats capabilities")?;
        owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[], current.current_runtime_scope(), current.current_scope_generation().get(), "policy-1", OFFERS,
            ).map_err(debug)?;
        if case == Case::Parity {
            assert_donor_matrix(&h, &owner, &mut admitted, deps.actor).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            return Ok(());
        }
        let landing = crate::foundation::MovementLocalPosition {
            x: 32544,
            y: 32515,
            floor: 7,
        };
        {
            let mut runtime = deps.runtime.lock().await;
            let mut movement = runtime.borrow_movement_position();
            let mut at = movement.read(deps.actor).map_err(debug)?;
            for x in 32535..=32544 {
                let next = crate::foundation::MovementLocalPosition { x, ..at.position() };
                at = movement.commit_cardinal(at, next).map_err(debug)?;
            }
            for y in 32514..=32515 {
                let next = crate::foundation::MovementLocalPosition { y, ..at.position() };
                at = movement.commit_cardinal(at, next).map_err(debug)?;
            }
            assert_eq!(at.position(), landing);
        }
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "tutorial fence")?
            .ok_or("tutorial fence")?;
        owner
            .reconcile_tutorial_position(fence, landing)
            .await
            .map_err(|()| "portal tutorial transition")?;
        let kind = COMMAND_TYPE_TUTORIAL_VOCATION;
        assert_eq!(
            exchange(&owner, &mut admitted, 1, kind, &[]).await?,
            (CommandStatus::Accepted, vec![31, 0]),
        );
        let session = admitted.game_session_id;
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let revision = owner
            .npc_vocation_fence(session)
            .await
            .ok_or("vocation fence")?
            .expected_character_revision;
        if case == Case::Choice {
            let next = admitted.continuity.next_command_id;
            let (status, stats) = exchange(
                &owner,
                &mut admitted,
                next,
                general::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[1, 0, 0, 1],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(&stats[19..21], &11_u16.to_le_bytes());
            assert_eq!(stats.last(), Some(&1));
            let next = admitted.continuity.next_command_id;
            let (status, skills) = exchange(
                &owner,
                &mut admitted,
                next,
                COMMAND_TYPE_SKILL_PROGRESS_QUERY,
                &[],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let sword = SkillProgressSnapshot::decode(&skills)
                .ok_or("before skills")?
                .skills[3];
            assert_eq!(
                (sword.level, sword.progress, sword.required, sword.percent),
                (11, 80, 100, 8000)
            );
            eprintln!("S16B_CAPTURE BEFORE stats={stats:?} skills={skills:?}");
        }
        if matches!(case, Case::Unavailable | Case::MismatchedBuild) {
            let live_before = live_stats(&owner, deps.actor, session).await?;
            let receipts_before = build_receipt_count(&h).await?;
            let next = admitted.continuity.next_command_id;
            assert_eq!(
                exchange(&owner, &mut admitted, next, kind, &[6]).await?,
                (CommandStatus::Rejected, vec![]),
                "the wire has no sixth vocation choice",
            );
            if case == Case::Unavailable {
                owner.active_generation = None;
            } else {
                // Simulate a newer durable training checkpoint that the actor did not install.
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE game_character_build_state SET magic_level=1 WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(41).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            let before = if case == Case::MismatchedBuild {
                let updated = h
                    .root
                    .read_character_build_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?;
                assert_eq!(updated.magic(), (1, 0));
                updated
            } else {
                before
            };
            if case == Case::Unavailable {
                // With no active content, a new inventory handshake cannot run.
                // Exercise the command owner on the session already admitted above.
                assert_eq!(owner.tutorial_vocation_wire(admitted, &[4]).await, None);
            } else {
                let next = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut admitted, next, kind, &[4]).await?,
                    (CommandStatus::Rejected, vec![])
                );
            }
            assert_eq!(
                h.root
                    .read_character_build_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                before
            );
            assert_eq!(
                owner
                    .npc_vocation_fence(session)
                    .await
                    .ok_or("unchanged fence")?
                    .expected_character_revision,
                revision
            );
            assert_eq!(live_stats(&owner, deps.actor, session).await?, live_before);
            assert_eq!(build_receipt_count(&h).await?, receipts_before);
            assert_eq!(grant_count(&h).await?, 0);
            assert!(
                owner
                    .states
                    .tutorial_sessions
                    .vocation(session)
                    .map_err(debug)?
                    .is_none()
            );
        } else {
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, deps.actor, session)
                    .ok_or("actor spell state")?
                    .set_health_for_test(1);
            }
            if case == Case::LostReply {
                let entered = Arc::new(Notify::new());
                let proceed = Arc::new(Notify::new());
                tokio::time::timeout(Duration::from_secs(10), async {
                    let mut choice = Box::pin(VOCATION_READBACK_PAUSE.scope(
                        (entered.clone(), proceed),
                        owner.tutorial_vocation_wire(admitted, &[4]),
                    ));
                    tokio::select! {
                        _ = entered.notified() => Ok(()),
                        result = &mut choice => Err(format!("choice replied before readback: {result:?}")),
                    }
                }).await??;
                let committed = h
                    .root
                    .read_character_build_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?;
                assert_eq!(committed.vocation(), "paladin");
                let grants = grant_count(&h).await?;
                let committed_revision = owner
                    .npc_vocation_fence(session)
                    .await
                    .ok_or("committed fence")?
                    .expected_character_revision;
                let saved = saved_pools(&h).await?;
                assert_eq!(saved, (195, 105));
                let current = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|()| "checkpoint fence")?
                    .ok_or("checkpoint fence")?;
                assert!(owner.track_restored(
                    session,
                    deps.actor,
                    &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                    current
                ));
                {
                    let mut runtime = deps.runtime.lock().await;
                    let mut movement = runtime.borrow_movement_position();
                    let at = movement.read(deps.actor).map_err(debug)?;
                    movement
                        .commit_cardinal(
                            at,
                            crate::foundation::MovementLocalPosition {
                                x: landing.x + 1,
                                ..landing
                            },
                        )
                        .map_err(debug)?;
                }
                let stale = admitted;
                let capture_entered = Arc::new(Notify::new());
                let capture_proceed = Arc::new(Notify::new());
                use crate::gameplay_transport::last_position::{
                    RETAINED_CAPTURE_PAUSE, RetainedCaptureBoundary,
                };
                let tick = RETAINED_CAPTURE_PAUSE.scope(
                    (
                        RetainedCaptureBoundary::AfterCapture,
                        capture_entered.clone(),
                        capture_proceed.clone(),
                    ),
                    owner.write_due_last_positions(true),
                );
                let reconnect = async {
                    capture_entered.notified().await;
                    let result: TestResult<AdmittedSession> = async {
                        owner.states.command_ingress.admit(session);
                        assert_eq!(
                            owner.lose_control(stale, Duration::ZERO, None).await,
                            ControlLossResult::Recorded
                        );
                        let token = RecoverySource::token(88)?;
                        owner
                            .resume_session(ResumeAttempt {
                                game_session_id: session,
                                recovery_material: token.as_bytes(),
                                transport: crate::foundation::AuthenticatedTransportRefV1::decode(
                                    &[88; 16],
                                )
                                .map_err(debug)?,
                                last_applied_server_sequence: stale.continuity.server_sequence,
                                supported_capabilities: stale
                                    .continuity
                                    .selected_capabilities
                                    .as_slice(),
                            })
                            .await
                            .map_err(|error| format!("{error:?}").into())
                    }
                    .await;
                    capture_proceed.notify_one();
                    result
                };
                let (failed_writes, reconnected) =
                    tokio::time::timeout(Duration::from_secs(10), async {
                        tokio::join!(tick, reconnect)
                    })
                    .await?;
                admitted = reconnected?;
                assert_eq!(failed_writes, 1);
                assert_eq!(saved_pools(&h).await?, saved);
                assert_eq!(
                    admitted.continuity.connection_generation,
                    stale.continuity.connection_generation + 1
                );
                assert!(owner.tutorial_vocation_wire(stale, &[4]).await.is_none());
                assert_eq!(
                    owner.tutorial_vocation_wire(admitted, &[4]).await,
                    Some(vec![0, 4])
                );
                assert_eq!(
                    owner
                        .npc_vocation_fence(session)
                        .await
                        .ok_or("resumed fence")?
                        .expected_character_revision,
                    committed_revision
                );
                assert_eq!(grant_count(&h).await?, grants);
                assert_eq!(
                    h.root
                        .read_character_build_state(&authority, fence.character_id)
                        .await
                        .map_err(debug)?,
                    committed
                );
            } else {
                let next = admitted.continuity.next_command_id;
                let choice = exchange(&owner, &mut admitted, next, kind, &[4]).await?;
                assert_eq!(choice, (CommandStatus::Accepted, vec![0, 4]));
                assert_eq!(
                    exchange(&owner, &mut admitted, next, kind, &[4]).await?,
                    (CommandStatus::DuplicateReplay, choice.1)
                );
            }
            let build = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(build.vocation(), "paladin");
            assert_eq!(build.magic(), (0, 0));
            // Crystal 201189f8 data/XML/vocations.xml:16,55. The first two sword
            // thresholds are 50/100 before choice and 50/60 for Paladin.
            // 50 + 80 cumulative tries therefore become level 12 with 20 tries.
            let mut converted = [(10, 0); 7];
            converted[2] = (12, 20);
            assert_eq!(build.skills(), converted);
            let next = admitted.continuity.next_command_id;
            let (status, page) = exchange(
                &owner,
                &mut admitted,
                next,
                COMMAND_TYPE_SKILL_PROGRESS_QUERY,
                &[],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let skills = SkillProgressSnapshot::decode(&page)
                .ok_or("skills reply")?
                .skills;
            assert_eq!(
                skills.map(|row| (row.level, row.progress, row.required, row.percent)),
                [
                    (0, 0, 1600, 0),
                    (10, 0, 50, 0),
                    (10, 0, 50, 0),
                    (12, 20, 72, 2778),
                    (10, 0, 50, 0),
                    (10, 0, 30, 0),
                    (10, 0, 100, 0),
                    (10, 0, 20, 0)
                ],
            );
            let next = admitted.continuity.next_command_id;
            let (status, general) = exchange(
                &owner,
                &mut admitted,
                next,
                general::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[1, 0, 0, 1],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            eprintln!(
                "S16B_CAPTURE {} stats={general:?} skills={page:?}",
                if case == Case::LostReply {
                    "RESUMED"
                } else {
                    "CONVERTED"
                }
            );
            assert_eq!(general.len(), 43);
            assert_eq!(&general[9..13], &9_u32.to_le_bytes());
            assert_eq!(&general[19..21], &12_u16.to_le_bytes());
            assert_eq!(&general[33..43], &[1, 195, 0, 0, 0, 105, 0, 0, 0, 8]);
            let (_, vitals) = owner
                .observe_actor_vitals(deps.actor, session)
                .await
                .ok_or("installed vitals")?;
            // TibiaWiki Formulae, Hit Points, Mana, and Capacity sections.
            assert_eq!(
                (
                    vitals.health,
                    vitals.max_health,
                    vitals.mana,
                    vitals.max_mana
                ),
                (195, 195, 105, 105)
            );
            let capacity = owner
                .observe_own_capacity(admitted)
                .await
                .ok_or("authoritative capacity")?;
            assert_eq!(capacity.capacity, 69_000);
            if case == Case::LostReply {
                {
                    let runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    states
                        .get_mut(&runtime, deps.actor, session)
                        .ok_or("settled actor")?
                        .set_health_for_test(194);
                }
                let next = admitted.continuity.next_command_id;
                let reply = exchange(&owner, &mut admitted, next, kind, &[4]).await?;
                assert_eq!(reply, (CommandStatus::Accepted, vec![0, 4]));
                let (_, vitals) = owner
                    .observe_actor_vitals(deps.actor, session)
                    .await
                    .ok_or("settled vitals")?;
                assert_eq!(
                    vitals.health, 194,
                    "a second selection does not refill again"
                );
            }
            let kit = oteryn_gameplay_items::starter_grant::newhaven_starter_items("paladin")
                .ok_or("Paladin starter kit")?;
            assert_eq!(grant_count(&h).await?, i64::try_from(kit.len())?);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn grant_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_starter_grants WHERE character_id=encode($1,'hex')::uuid AND template_key LIKE 'oteryn:starter.newhaven.%'",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn seed_trained_vocationless_build(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    all_families: bool,
) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    };

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_progression_state SET level=9,total_experience=6400 \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;

    let formula = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("native training formula")?;
    let fence = owner
        .npc_vocation_fence(session)
        .await
        .ok_or("training fence")?;
    let (magic, mut skills) = if all_families {
        ((1, 400), [(11, 1); 7])
    } else {
        ((0, 0), [(10, 0); 7])
    };
    skills[2] = (11, 80);
    let request = BuildChangeRequest {
        occurrence: BuildOccurrence::from_bytes(id(89)).map_err(debug)?,
        cause: BuildCause::Training,
        before: DurableBuildState::default(),
        after: DurableBuildState::new("none", magic, skills).map_err(debug)?,
        pruned_stance: None,
    };
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let outcome = slot
        .commit_build(
            &h.root,
            owner.character,
            owner.holder,
            fence,
            request,
            formula,
            Some(fence.expected_character_revision),
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, BuildCommitOutcome::Committed(_)));
    Ok(())
}

async fn assert_donor_matrix(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::durability::character_build::BuildOccurrence;
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };
    use crate::gameplay_transport::vocation_choice::vocation_choice_request;
    use crate::spell::Vocation;

    let formula = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("native formula")?;
    let character = admitted
        .item_fence
        .ok_or("current item fence")?
        .character_id;
    let session = admitted.game_session_id;
    let before = h
        .root
        .read_character_build_state(owner.character, character)
        .await
        .map_err(debug)?;
    let original_actor = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("vocationless actor")?
            .clone()
    };
    // Crystal 201189f8 data/XML/vocations.xml:10–163 and
    // src/creatures/players/vocations/vocation.cpp:376–415.
    // Monk skill growth and Global level-9 stats use https://tibia.fandom.com/wiki/Formulae.
    // Each row gives the independently calculated sword (level, tries, next cost, basis points),
    // then the expected HP, MP and capacity in centi-ounces at level 9.
    let rows = [
        ("none", (11, 80, 100, 8000), (190, 95, 74_000)),
        ("knight", (12, 25, 60, 4167), (200, 95, 69_500)),
        ("elite_knight", (12, 25, 60, 4167), (200, 95, 69_500)),
        ("paladin", (12, 20, 72, 2778), (195, 105, 69_000)),
        ("royal_paladin", (12, 20, 72, 2778), (195, 105, 69_000)),
        ("druid", (11, 80, 89, 8989), (190, 120, 68_000)),
        ("elder_druid", (11, 80, 89, 8989), (190, 120, 68_000)),
        ("sorcerer", (11, 80, 100, 8000), (190, 120, 68_000)),
        ("master_sorcerer", (11, 80, 100, 8000), (190, 120, 68_000)),
        ("monk", (12, 11, 97, 1134), (195, 100, 69_500)),
        ("exalted_monk", (12, 11, 97, 1134), (195, 100, 69_500)),
    ];
    for (index, (vocation, sword, (health, mana, capacity))) in rows.into_iter().enumerate() {
        let request = vocation_choice_request(
            BuildOccurrence::from_bytes(id(70)).map_err(debug)?,
            before.clone(),
            vocation,
            formula,
            None,
        )
        .map_err(debug)?;
        assert_eq!(request.after.magic(), (1, 400), "{vocation}");
        let mut expected = [(11, 1); 7];
        expected[2] = (sword.0, sword.1);
        assert_eq!(request.after.skills(), expected, "{vocation}");
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_character_build_state SET vocation=$2,sword_level=$3,sword_tries=$4 \
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(character.as_bytes().as_slice())
        .bind(request.after.vocation())
        .bind(i32::from(sword.0))
        .bind(i64::try_from(sword.1)?)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let (status, payload) = exchange(
            owner,
            admitted,
            u64::try_from(index)? + 1,
            COMMAND_TYPE_SKILL_PROGRESS_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted, "{vocation}");
        let page = SkillProgressSnapshot::decode(&payload).ok_or("skill rows")?;
        let projected = page.skills[3];
        assert_eq!(
            (
                projected.level,
                projected.progress,
                projected.required,
                projected.percent
            ),
            sword,
            "{vocation}"
        );
        let costs = match vocation {
            "none" => [6400, 75, 100, 100, 100, 60, 150, 22],
            "sorcerer" | "master_sorcerer" => [1760, 75, 100, 100, 100, 60, 150, 22],
            "druid" | "elder_druid" => [1760, 75, 89, 89, 89, 53, 150, 22],
            "knight" | "elite_knight" => [4800, 55, 55, 60, 55, 41, 110, 22],
            "paladin" | "royal_paladin" => [2239, 60, 60, 72, 60, 33, 110, 22],
            "monk" | "exalted_monk" => [2079, 55, 69, 97, 69, 45, 114, 22],
            _ => return Err(format!("no donor row for {vocation}").into()),
        };
        assert_eq!(page.skills.map(|row| row.required), costs, "{vocation}");
        assert_eq!(
            page.skills.map(|row| row.progress),
            [400, 1, 1, sword.1, 1, 1, 1, 1],
            "{vocation}"
        );
        let facts = match load_character_cast_facts(&h.root, owner.character, character).await {
            CastFactsLoad::NoVocation { facts, .. } if vocation == "none" => facts,
            CastFactsLoad::Ready { facts, .. } if vocation != "none" => facts,
            outcome => return Err(format!("{vocation}: {outcome:?}").into()),
        };
        assert_eq!(Some(facts.vocation), Vocation::from_key(vocation));
        assert_eq!(
            (facts.level, facts.max_health, facts.max_mana),
            (9, health, mana),
            "{vocation}"
        );
        assert_eq!(
            owner
                .observe_own_capacity(*admitted)
                .await
                .ok_or("projected capacity")?
                .capacity,
            capacity,
            "{vocation}"
        );
        if vocation != "none" {
            let mut wounded = original_actor.clone();
            wounded.restore_saved_vitals(1, 2);
            let installed = wounded
                .after_first_vocation(&before, &request.after, facts, formula, owner.owner_now())
                .ok_or_else(|| format!("install {vocation}"))?;
            assert_eq!(
                (installed.vitals().health, installed.vitals().mana),
                (health, mana),
                "{vocation}"
            );
        }
    }
    Ok(())
}

async fn saved_pools(h: &Harness) -> TestResult<(i32, i32)> {
    Ok(sqlx::query_as(
        "SELECT health,mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn build_receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_build_receipts WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn live_stats(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<(
    crate::spell::cast::CharacterCastFacts,
    oteryn_protocol_oteryn::actor_spell::ActorVitals,
)> {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, session)
        .ok_or("live actor")?;
    Ok((state.character_facts(), state.vitals()))
}
