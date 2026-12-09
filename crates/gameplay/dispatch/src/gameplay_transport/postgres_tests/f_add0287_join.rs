use super::fixture::{Harness, debug, run};
use super::item_look_fixtures::read_frame;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::tutorial_vitals_fixture::admit;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::{
    MessageType, actor_spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1, decode_wire_envelope,
};
use std::io::{Error, ErrorKind};
use std::time::Duration;

#[test]
fn selected_spell_catalog_query_failure_closes_join_before_snapshot_commit() -> TestResult {
    scenario_thread::run("f_add0287_join", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "f_add0287_join", false, false).await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            admit(&owner, &deps, &request).await?;
            let admitted = select_catalog(deps.admitted)?;
            assert!(
                owner
                    .observe_spell_catalog(deps.actor, admitted.game_session_id)
                    .await
                    .is_some()
            );
            sqlx::query(
                "ALTER TABLE game_character_known_spells RENAME TO unavailable_known_spells",
            )
            .execute(&h.pool)
            .await?;

            let (server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let mut server = server;
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await
            };
            let receiving = async move {
                loop {
                    let frame = match read_frame(&mut client).await {
                        Ok(frame) => frame,
                        Err(error)
                            if error
                                .downcast_ref::<Error>()
                                .is_some_and(|error| error.kind() == ErrorKind::UnexpectedEof) =>
                        {
                            return Ok::<_, Box<dyn std::error::Error>>(());
                        }
                        Err(error) => return Err(error),
                    };
                    assert_ne!(
                        decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                        MessageType::SnapshotCommit,
                        "join published a snapshot while its selected spell catalog was unavailable"
                    );
                }
            };
            let (end, received) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::join!(serving, receiving)
            })
            .await?;
            received?;
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{end:?}"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED selected_spell_catalog_query_failure_closes_join_before_snapshot_commit"
            );
            Ok(())
        })
    })
}

#[test]
fn served_catalog_matches_tibia_spell_costs_groups_and_vocations() -> TestResult {
    use crate::spell::Vocation;

    scenario_thread::run("f_add0287_parity", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_add0287_parity", false, false)
                .await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let entry = Dependencies::new()?;
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    entry.admitted.world_id,
                    "content-1",
                )?;
            let book = controller
                .active()
                .and_then(|active| active.native_gameplay())
                .ok_or("native spell book")?
                .spell_book();
            let deps = Dependencies::with_content(
                crate::foundation::ChannelContentPin::test(entry.admitted.world_id),
                entry.room,
                book.clone(),
            )?;
            let owner = deps.owner(&h, &authority);
            admit(&owner, &deps, &request).await?;
            let admitted = select_catalog(deps.admitted)?;
            for (vocation, level, expected) in [
                (
                    Vocation::Sorcerer,
                    44,
                    [Some(true), Some(true), Some(false)],
                ),
                (Vocation::Sorcerer, 45, [Some(true), Some(true), Some(true)]),
                (Vocation::Druid, 45, [Some(true), Some(true), None]),
                (Vocation::Knight, 45, [None, None, None]),
            ] {
                {
                    let runtime = deps.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    let state = states
                        .get_mut(&runtime, deps.actor, admitted.game_session_id)
                        .ok_or("admitted caster")?;
                    state.facts.level = level;
                    state.facts.vocation = vocation;
                }
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let receive = async move { read_catalog_join(&mut client).await };
                let (end, entries) = tokio::time::timeout(Duration::from_secs(20), async {
                    tokio::join!(
                        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                        receive
                    )
                })
                .await?;
                let entries = entries?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                assert!(
                    entries
                        .windows(2)
                        .all(|pair| pair[0].cast_index < pair[1].cast_index)
                );
                // TibiaWiki pages, May 2026 revisions:
                // https://tibia.fandom.com/wiki/Light_Healing
                // https://tibia.fandom.com/wiki/Flame_Strike
                // https://tibia.fandom.com/wiki/Sudden_Death
                // Native group ordinals are attack=1, healing=2, support=3, from
                // tools/content-schema/spell-authoring/cooldown-groups.json:5.
                for ((words, level, mana, soul, group), available) in [
                    ("exura", 8, 20, 0, 2),
                    ("exori flam", 8, 20, 0, 1),
                    ("adori gran mort", 45, 985, 5, 3),
                ]
                .into_iter()
                .zip(expected)
                {
                    let entry = entries.iter().find(|entry| entry.words == words);
                    assert_eq!(
                        entry.map(|entry| (
                            entry.level,
                            entry.mana,
                            entry.mana_percent,
                            entry.soul,
                            entry.cooldown_groups.as_slice(),
                            entry.available
                        )),
                        available.map(|available| (
                            level,
                            mana,
                            false,
                            soul,
                            std::slice::from_ref(&group),
                            available
                        )),
                        "{words} for {vocation:?}"
                    );
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED served_catalog_matches_tibia_spell_costs_groups_and_vocations"
            );
            Ok(())
        })
    })
}

fn select_catalog(
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_ACTOR_SPELL_CATALOG_V1],
    )
    .ok_or("catalog capability")?;
    Ok(admitted)
}

async fn read_catalog_join(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<Vec<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry>> {
    use oteryn_protocol_oteryn::actor_spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, decode_catalog,
    };
    let mut entries = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotCommit => {
                return entries.ok_or_else(|| "catalog domain absent".into());
            }
            MessageType::SnapshotChunk => {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())
                        .map_err(debug)?;
                for domain in domains
                    .into_iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_ACTOR_SPELL_CATALOG)
                {
                    assert_eq!((domain.revision, domain.snapshot_type), (1, 1));
                    assert!(
                        entries
                            .replace(decode_catalog(domain.payload).map_err(debug)?)
                            .is_none()
                    );
                }
            }
            _ => {}
        }
    }
}

#[test]
fn unavailable_catalog_refresh_keeps_revision_until_durable_grant_can_be_read() -> TestResult {
    use crate::durability::character_progression::CharacterProgressionError;
    use crate::gameplay_transport::{AdmissionRefusal, AdmissionRetryBudget};
    use oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG;
    use std::collections::BTreeSet;

    scenario_thread::run("f_add0287_refresh", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_add0287_refresh", false, false)
                .await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            admit(&owner, &deps, &request).await?;
            let admitted = select_catalog(deps.admitted)?;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "spell grant fence")?
                .ok_or("spell grant session")?;
            let keys: Vec<_> = deps
                .spells
                .spells
                .iter()
                .take(3)
                .map(|spell| spell.key.clone())
                .collect();
            assert_eq!(keys.len(), 3);
            h.root
                .acquire_automatic_spells(
                    &authority,
                    &h.node,
                    fence,
                    &BTreeSet::from([keys[0].clone()]),
                )
                .await
                .map_err(debug)?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let h_ref = &h;
            let authority_ref = &authority;
            let cadence = &owner.states.test_vitals_momentum_checked;
            let player = async move {
                let h = h_ref;
                let authority = authority_ref;
                let initial = read_catalog_join(&mut client).await?;
                let first_cast = initial
                    .iter()
                    .find(|entry| entry.learned)
                    .ok_or("initial grant")?
                    .cast_index;
                let mut blocker = h.pool.begin().await?;
                let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *blocker)
                    .await?;
                sqlx::query("LOCK TABLE game_character_known_spells IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *blocker)
                    .await?;
                let (reader, started) = wait_for_catalog_read(&h.pool, pid, "").await?;
                let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
                    .bind(reader)
                    .fetch_one(&h.pool)
                    .await?;
                assert!(cancelled);
                // Leave the lock in place until the server has attempted another read.
                wait_for_catalog_read(&h.pool, pid, &started).await?;
                blocker.rollback().await?;

                for (offset, key) in keys.iter().enumerate().skip(1) {
                    super::maintain_ready(&h.root).await?;
                    let eligible = BTreeSet::from([key.clone()]);
                    AdmissionRetryBudget::for_root(&admitted.game_session_id, &h.root)
                        .retry_unavailable(async || {
                            h.root
                                .acquire_automatic_spells(authority, &h.node, fence, &eligible)
                                .await
                                .map_err(|error| match error {
                                    CharacterProgressionError::Unavailable(error)
                                        if error.is_holder_unavailable() =>
                                    {
                                        AdmissionRefusal::Unavailable
                                    }
                                    _ => AdmissionRefusal::Rejected,
                                })
                        })
                        .await
                        .map_err(debug)?;
                    loop {
                        let frame = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        if envelope.message_type() != MessageType::StateDelta {
                            continue;
                        }
                        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                            .map_err(debug)?;
                        if delta.domain_id != STATE_DOMAIN_ACTOR_SPELL_CATALOG {
                            continue;
                        }
                        let base = u64::try_from(offset)?;
                        assert_eq!(
                            (delta.base_revision, delta.new_revision, delta.delta_type),
                            (base, base + 1, 1)
                        );
                        let entries = oteryn_protocol_oteryn::actor_spell_catalog::decode_catalog(
                            delta.payload,
                        )
                        .map_err(debug)?;
                        assert_eq!(
                            entries.iter().filter(|entry| entry.learned).count(),
                            offset + 1
                        );
                        assert!(
                            entries
                                .iter()
                                .any(|entry| entry.cast_index == first_cast && entry.learned)
                        );
                        // At least one unchanged catalog observation runs between the
                        // two grants. A duplicate would be the next domain frame read.
                        if offset == 1 {
                            for _ in 0..3 {
                                cadence.notified().await;
                            }
                        }
                        break;
                    }
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (end, result) = tokio::time::timeout(Duration::from_secs(45), async {
                tokio::join!(
                    serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                    player
                )
            })
            .await?;
            result?;
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{end:?}"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED unavailable_catalog_refresh_keeps_revision_until_durable_grant_can_be_read"
            );
            Ok(())
        })
    })
}

async fn wait_for_catalog_read(
    pool: &sqlx::PgPool,
    blocker: i32,
    previous: &str,
) -> TestResult<(i32, String)> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let reader = sqlx::query_as(
                "SELECT pid, query_start::text FROM pg_stat_activity \
                 WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid)) \
                 AND query LIKE 'SELECT spell_key FROM game_character_known_spells%' \
                 AND query_start::text <> $2 LIMIT 1",
            )
            .bind(blocker)
            .bind(previous)
            .fetch_optional(pool)
            .await?;
            if let Some(reader) = reader {
                return Ok::<_, Box<dyn std::error::Error>>(reader);
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

#[test]
fn live_level_refresh_grants_light_healing_and_publishes_its_eligibility() -> TestResult {
    level_up_catalog(false)
}

#[test]
fn lost_catalog_reply_reconnects_with_one_grant_and_fences_old_writer() -> TestResult {
    level_up_catalog(true)
}

fn level_up_catalog(lose_reply: bool) -> TestResult {
    use super::death_ml_loss_composed_fixtures::current_fence;
    use super::fixture::id;
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    use crate::gameplay_transport::connection::ControlLossResult;
    use std::collections::BTreeSet;

    scenario_thread::run("f_add0287_level", move || {
        run(async move |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "f_add0287_level", false, false).await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let active = controller.active().ok_or("active generation")?;
            let formula = active
                .native_gameplay()
                .and_then(|native| native.training_formula())
                .ok_or("vocation formula")?;
            let recovery = RecoverySource::start(&h).await?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.evidence = &recovery.evidence;
            let mut admitted = select_catalog(deps.admitted)?;
            let session = admitted.game_session_id;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            let progression = owner.progression_binding(session).ok_or("progression")?;
            let fence = current_fence(&owner, session).await?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    fence,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before: DurableBuildState::default(),
                        after: convert_vocation(formula, &DurableBuildState::default(), "druid")
                            .map_err(debug)?,
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            // As in the vitals seed, use the fallback equipment catalogue for initial entry.
            owner.active_generation = None;
            admit(&owner, &deps, &request).await?;
            owner.active_generation = Some(active);
            let fence = current_fence(&owner, session).await?;
            admitted.item_fence = Some(fence.item_fence());
            let previous = h
                .root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("initial experience")?;
            let threshold = progression
                .policy
                .thresholds
                .iter()
                .find(|row| row.level == 8)
                .ok_or("level 8 threshold")?;
            let award = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: threshold
                    .minimum_experience
                    .checked_sub(previous.total_experience)
                    .map_err(debug)?,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            };
            let key = "candidate:spell/light_healing".to_owned();
            let expected = BTreeSet::from([key.clone(), "candidate:spell/magic_patch".to_owned()]);
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let player = async {
                let initial = read_catalog_join(&mut client).await?;
                let light = initial
                    .iter()
                    .find(|entry| entry.words == "exura")
                    .ok_or("Light Healing at join")?;
                assert!(!light.learned && !light.available);
                // Stage a committed experience reward and let the live connection's cadence
                // qualify the durable grant, install the level and publish the replacement.
                let outcome = h
                    .root
                    .commit_character_experience(&authority, &h.node, fence, award.clone())
                    .await
                    .map_err(debug)?;
                assert!(matches!(outcome, ExperienceCommitOutcome::Committed(_)));
                owner.states.level_refresh.mark(
                    crate::gameplay_transport::level_up_live::leveled_character(&outcome),
                );
                if lose_reply {
                    // Observe the commit via a separate database session and drop the transport
                    // without reading the catalog replacement from the peer.
                    loop {
                        let keys: Vec<String> = sqlx::query_scalar("SELECT spell_key FROM game_character_known_spells ORDER BY spell_key LIMIT 10")
                            .fetch_all(&h.pool).await?;
                        if keys.iter().any(|learned| learned == &key) {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                } else {
                    let updated = read_first_catalog_replacement(
                        &mut client,
                        admitted.continuity.connection_generation,
                    )
                    .await?;
                    let spell = updated
                        .iter()
                        .find(|entry| entry.cast_index == light.cast_index)
                        .ok_or("replacement Light Healing")?;
                    assert!(spell.learned && spell.available);
                    assert_eq!(spell.words, "exura");
                }
                drop(client);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (end, result) = tokio::time::timeout(Duration::from_secs(45), async {
                tokio::join!(
                    serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                    player
                )
            })
            .await?;
            result?;
            let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                return Err(format!("catalog transport ended: {end:?}").into());
            };
            let learned = h
                .root
                .read_character_known_spells(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(learned, expected);
            if lose_reply {
                let old_fence = current_fence(&owner, session).await?;
                let before: String = sqlx::query_scalar(
                    "SELECT learned_at::text FROM game_character_known_spells WHERE spell_key=$1",
                )
                .bind(&key)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(ended, Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(7)?;
                let resumed = resume_same_session(
                    &owner,
                    session,
                    &token,
                    10,
                    admitted.continuity.selected_capabilities.as_slice(),
                )
                .await?;
                assert_eq!(
                    resumed.continuity.connection_generation,
                    admitted.continuity.connection_generation + 1
                );
                let current = current_fence(&owner, session).await?;
                assert!(
                    h.root
                        .acquire_automatic_spells(
                            &authority,
                            &h.node,
                            old_fence,
                            &BTreeSet::from(["f_add0287:stale".to_owned()])
                        )
                        .await
                        .is_err()
                );
                // The receipt binds the original Character revision across transports.
                let mut replay_fence = current;
                replay_fence.expected_character_revision = fence.expected_character_revision;
                let replay = h
                    .root
                    .commit_character_experience(&authority, &h.node, replay_fence, award)
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    replay,
                    ExperienceCommitOutcome::AlreadyCommitted(_)
                ));
                let recovered_xp = h
                    .root
                    .read_character_progression(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("recovered experience")?;
                assert_eq!(
                    (recovered_xp.level, recovered_xp.total_experience),
                    (8, threshold.minimum_experience)
                );
                assert!(
                    owner
                        .reconcile_automatic_spells(
                            current.character_id,
                            session,
                            current.expected_character_revision,
                            8,
                            crate::spell::Vocation::Druid
                        )
                        .await
                );
                let after: String = sqlx::query_scalar(
                    "SELECT learned_at::text FROM game_character_known_spells WHERE spell_key=$1",
                )
                .bind(&key)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(after, before);
                assert_eq!(
                    h.root
                        .read_character_known_spells(&authority, fence.character_id)
                        .await
                        .map_err(debug)?,
                    expected,
                );
                let (mut server, mut replacement) = tokio::io::duplex(1 << 20);
                let receive = async move { read_catalog_join(&mut replacement).await };
                let (_, snapshot) = tokio::time::timeout(Duration::from_secs(20), async {
                    tokio::join!(
                        serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS),
                        receive
                    )
                })
                .await?;
                assert_eq!(
                    snapshot?
                        .iter()
                        .filter(|entry| entry.learned)
                        .map(|entry| (entry.words.as_str(), entry.available))
                        .collect::<BTreeSet<_>>(),
                    BTreeSet::from([("exura", true), ("exura infir", true)])
                );
                eprintln!(
                    "POSTGRES_CASE_COMPLETED lost_catalog_reply_reconnects_with_one_grant_and_fences_old_writer"
                );
            } else {
                eprintln!(
                    "POSTGRES_CASE_COMPLETED live_level_refresh_grants_light_healing_and_publishes_its_eligibility"
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn read_first_catalog_replacement(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
) -> TestResult<Vec<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry>> {
    use oteryn_protocol_oteryn::actor_spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, decode_catalog,
    };
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta =
            oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == STATE_DOMAIN_ACTOR_SPELL_CATALOG {
            assert_eq!(envelope.connection_generation(), generation);
            assert_eq!(
                (delta.base_revision, delta.new_revision, delta.delta_type),
                (1, 2, 1)
            );
            return decode_catalog(delta.payload).map_err(|error| debug(error).into());
        }
    }
}
