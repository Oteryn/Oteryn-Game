//! Fire's fiftieth native death, achievement and completion are one durable commit.

use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use oteryn_gameplay_quests::quest::world_callbacks::Callback;

use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_protocol_oteryn::world_spatial::StepDirection;

const QUEST: &str = "oteryn:quest.authored.fire_from_the_earth_mini_world_change";

const KILLS: &str = "oteryn:quest-progress/world-change-journal/fire_from_the_earth/kills";

const ACHIEVEMENT: &str = "oteryn:achievement/fire_from_the_earth";

const CREATURES: &[&str] = &[
    "diabolic_imp",
    "dragon",
    "dragon_hatchling",
    "dragon_lord",
    "dragon_lord_hatchling",
    "dragonling",
    "hellfire_fighter",
];

async fn live(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<Vec<crate::foundation::ExactActorRef>> {
    let mut actors = Vec::new();
    for creature in CREATURES {
        actors.extend(
            super::engworldchg_journals_fixtures::live_creatures(
                owner,
                &format!("oteryn:creature.{creature}"),
            )
            .await?,
        );
    }
    Ok(actors)
}

async fn achievements(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(ACHIEVEMENT)
    .fetch_one(&h.pool)
    .await?)
}

async fn completions(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    entry: &Callback,
) -> TestResult<u64> {
    super::qengine_kill_stories_fixtures::death(owner, admitted, "oteryn:creature.dragon", 26000)
        .await?;
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, KILLS).await?,
        0
    );
    assert_eq!(achievements(h).await?, 0);
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    assert_eq!(
        super::engworldchg_journals_fixtures::use_marker(owner, admitted, entry, 1).await?,
        UseDisposition::Rejected
    );
    assert!(
        live(owner).await?.is_empty(),
        "unfenced activation cannot publish the fiery cohort"
    );
    owner.premium_coordinator = premium;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let mut command = 2;
    assert_eq!(
        super::engworldchg_journals_fixtures::use_marker(owner, admitted, entry, command).await?,
        UseDisposition::Committed
    );
    command += 1;
    let mut credited = 0_i64;
    for wave in 0..8_u64 {
        let cohort = live(owner).await?;
        assert_eq!(
            cohort.len(),
            7,
            "native USE must publish all seven source creature kinds"
        );
        for (ordinal, actor) in cohort.into_iter().enumerate() {
            super::engworldchg_journals_fixtures::kill_actor(
                owner,
                admitted,
                actor,
                27000 + wave * 7 + u64::try_from(ordinal)?,
            )
            .await?;
            credited += 1;
            assert_eq!(
                super::engworldchg_journals_fixtures::value(h, KILLS).await?,
                credited
            );
            assert_eq!(
                achievements(h).await?,
                i64::from(credited == 50),
                "no early or repeat achievement"
            );
            assert_eq!(completions(h).await?, i64::from(credited == 50));
            if credited == 50 {
                assert!(
                    live(owner).await?.is_empty(),
                    "the last receipt must retire the six surviving actors"
                );
                break;
            }
        }
        if credited == 50 {
            break;
        }
        super::engworldchg_journals_fixtures::step(owner, admitted, command, StepDirection::North)
            .await?;
        command += 1;
        assert_eq!(
            super::engworldchg_journals_fixtures::use_marker(owner, admitted, entry, command)
                .await?,
            UseDisposition::Committed
        );
        command += 1;
    }
    assert_eq!(credited, 50);
    let atomic: bool = sqlx::query_scalar("SELECT q.xmin=r.xmin AND q.xmin=a.xmin AND q.xmin=t.xmin FROM game_character_quest_receipts q JOIN game_account_achievement_grant_requests r ON r.character_id=q.character_id AND r.achievement_key=$1 AND r.source_kind='oteryn:world-change-journal-goal' JOIN game_account_achievements a ON a.account_id=r.account_id AND a.achievement_key=r.achievement_key JOIN game_character_quest_tracks t ON t.character_id=q.character_id AND t.track_key=$2 WHERE q.quest_key=$3 AND q.completes")
        .bind(ACHIEVEMENT).bind(KILLS).bind(QUEST).fetch_one(&h.pool).await?;
    assert!(
        atomic,
        "counter, completion, grant request and account fact must share one PostgreSQL transaction"
    );
    super::engworldchg_journals_fixtures::step(owner, admitted, command, StepDirection::North)
        .await?;
    command += 1;
    assert_eq!(
        super::engworldchg_journals_fixtures::use_marker(owner, admitted, entry, command).await?,
        UseDisposition::Rejected
    );
    command += 1;
    assert!(live(owner).await?.is_empty());
    super::qengine_kill_stories_fixtures::death(owner, admitted, "oteryn:creature.dragon", 28000)
        .await?;
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, KILLS).await?,
        50
    );
    assert_eq!(achievements(h).await?, 1);
    assert_eq!(completions(h).await?, 1);
    let requests: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key=$1",
    )
    .bind(ACHIEVEMENT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(requests, 1);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let state = h
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(KILLS), Some(&50));
    Ok(command)
}

/// Counts the "questlog updated" lines among the frames received so far.
fn questlog_lines(frames: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>) -> TestResult<usize> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use oteryn_protocol_oteryn::zones_nologout::{
        STATE_DOMAIN_SERVER_MESSAGES, ServerMessage, decode_server_message,
    };
    let expected = ServerMessage::Advance("Your questlog has been updated.".into());
    let mut lines = 0;
    while let Ok(frame) = frames.try_recv() {
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta =
            oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == STATE_DOMAIN_SERVER_MESSAGES
            && decode_server_message(delta.payload).is_ok_and(|message| message == expected)
        {
            lines += 1;
        }
    }
    Ok(lines)
}

pub(super) async fn spell_batch_notices(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    entry: &Callback,
) -> TestResult {
    use crate::foundation::runtime_actor_spell_types::{
        OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };
    use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{
        FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    };
    use tokio::io::AsyncReadExt;

    assert_eq!(
        super::engworldchg_journals_fixtures::use_marker(owner, admitted, entry, 1).await?,
        UseDisposition::Committed,
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
                oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            ],
        )
        .ok_or("quest notice capabilities")?;
    // The server writes at most one "questlog updated" line per served refresh
    // (quest_log_connection_tests.rs, once_per_frame), so read it from a live wire.
    // `connection` is only polled inside the `select!` blocks: the deaths below
    // commit while it is parked, and its next refresh sees the whole batch.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let (sender, mut frames) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let reading = async move {
        loop {
            let mut length = [0_u8; 4];
            if client.read_exact(&mut length).await.is_err() {
                break;
            }
            let mut frame = vec![0_u8; u32::from_be_bytes(length) as usize];
            if client.read_exact(&mut frame).await.is_err() || sender.send(frame).is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    let initial = *admitted;
    let mut connection = Box::pin(async {
        tokio::select! {
            end = serve_admitted(&mut server, initial, owner, IDLE_LIVENESS) => end,
            () = reading => std::future::pending().await,
        }
    });
    tokio::select! {
        end = &mut connection => return Err(format!("serving ended at join: {end:?}").into()),
        joined = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                let frame = frames.recv().await.ok_or("join frames")?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            // The notice compares two copies, and a join whose first read was unavailable
            // has none yet: let one periodic refresh set the baseline before parking.
            tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
            TestResult::Ok(())
        }) => joined??,
    }
    questlog_lines(&mut frames)?; // discard what the join wrote
    let actor = admitted.runtime_actor.ok_or("spell caster")?;
    let session = admitted.game_session_id;
    // A death credits the counters and the party the Channel holds at that moment. The
    // join publishes both behind other holder work, so wait for them, not for a duration.
    // The wait is asked first: once it is over the connection gets no further turn, in which it
    // could take the holder again and keep it while it is parked.
    let ready = tokio::select! {
        biased;
        ready = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                owner.refresh_quest_session(session, false).await;
                let copied = owner
                    .states
                    .quest_sessions
                    .lock()
                    .is_ok_and(|sessions| {
                        sessions.get(&session).is_some_and(|entry| entry.copy.is_some())
                    });
                if copied && owner.refresh_source_party_presence(actor, session).await {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            // Let the connection finish a turn that waited for this one before it is parked. A
            // parked turn would keep the holder that the deaths below need.
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            while owner.root.await_ready().await.is_err() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }) => ready,
        end = &mut connection => return Err(format!("serving ended before batch: {end:?}").into()),
    };
    ready.map_err(|_| "the join never published the quest copy and the party")?;
    questlog_lines(&mut frames)?; // the baseline refresh itself changes no counter
    let now = owner.owner_now();
    let targets: Vec<_> = live(owner).await?.into_iter().take(2).collect();
    assert_eq!(targets.len(), 2);
    let (batch, original) = {
        let mut runtime = owner.runtime.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let mut effects = Vec::new();
        for (ordinal, target) in targets.into_iter().enumerate() {
            runtime.set_test_creature_health(target, 1).map_err(debug)?;
            effects.push(OwnerCombatEffect {
                target,
                sub_ordinal: u16::try_from(ordinal)?,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: 1,
                },
            });
        }
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: lease.character_id(),
            current_lease_generation: lease.generation(),
            command: CommandRef::new(session, CommandId::new(30).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "fire-from-the-earth:two-lethal-targets".into(),
                revisions: ["r1"; 5].map(str::to_owned),
            },
            binding: b"fire-from-the-earth:two-lethal-targets".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1_000,
            effects,
            deferred: None,
        };
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(receipt.applied);
        let states = owner.states.spell_states.try_lock()?;
        let attack = owner.states.attack.try_lock()?;
        owner.record_spell_kills_locked(&attack, &states, &mut runtime, std::iter::once(&receipt));
        (batch, receipt)
    };
    super::grizzly_npc_fixtures::questpc8_campaign::drain_lethal(owner, admitted).await?;
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, KILLS).await?,
        2,
        "both deaths are credited before the notice is awaited"
    );
    {
        let sessions = owner.states.quest_sessions.lock().map_err(|_| "sessions")?;
        let copy = sessions
            .get(&session)
            .and_then(|entry| entry.copy.as_ref())
            .ok_or("the session keeps its quest copy after the deaths")?;
        assert_eq!(
            copy.tracks().get(KILLS),
            Some(&2),
            "the credited deaths reach the session copy"
        );
    }
    // More than two quest-log refresh periods.
    tokio::select! {
        end = &mut connection => return Err(format!("serving ended after batch: {end:?}").into()),
        () = tokio::time::sleep(std::time::Duration::from_millis(2_500)) => {}
    }
    assert_eq!(
        questlog_lines(&mut frames)?,
        1,
        "one batch of deaths notifies once"
    );
    {
        let mut runtime = owner.runtime.lock().await;
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let replay = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(!replay.applied);
        assert_eq!(replay.effects, original.effects);
        let states = owner.states.spell_states.try_lock()?;
        let attack = owner.states.attack.try_lock()?;
        owner.record_spell_kills_locked(&attack, &states, &mut runtime, std::iter::once(&replay));
    }
    super::grizzly_npc_fixtures::questpc8_campaign::drain_lethal(owner, admitted).await?;
    tokio::select! {
        end = &mut connection => return Err(format!("serving ended after replay: {end:?}").into()),
        () = tokio::time::sleep(std::time::Duration::from_millis(2_500)) => {}
    }
    assert_eq!(
        questlog_lines(&mut frames)?,
        0,
        "a replay does not notify again"
    );
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, KILLS).await?,
        2
    );
    Ok(())
}
