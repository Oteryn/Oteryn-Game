//! The background save of a Channel on PostgreSQL (DUR-02 section 6.1): one transaction for the
//! whole play, settled by its number, refused for an ended session and never over newer values.
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, context, debug,
    fence, id, runtime, scope,
};
use crate::domain::bestiary::BestiaryRace;
use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
use crate::domain::{CharacterId, character_build::skill_tries_required};
use crate::durability::bestiary_progress::{
    BestiaryCredit, BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest,
};
use crate::durability::channel_batch::{
    ChannelBatch, ChannelBatchId, ChannelStore, CharacterSave, ConditionValue, DurableChannelStore,
    ExperienceGroup, ExperiencePoint, ExperienceRules, KillFacts, KillMember, PositionValue,
    SAVE_STREAMS, SaveOutcome, SaveRefusalReason, SaveSession, SavedBatch, TrainingChange,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_build::{BuildFormula, BuildOccurrence, DurableBuildState};
use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
use crate::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastPositionWrite, LastVitals,
};
use crate::durability::character_progression::{
    ExperienceCommitOutcome, ExperienceRewardOccurrence,
};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::hunting_xp::HuntingXpModifiers;
use crate::durability::party_kill_xp::reconcile_in_transaction;
use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::durability::with_single_stalled_commit_response;
use crate::foundation::{GameSessionId, ScopeOwnershipGeneration, WorldId};
use crate::gameplay_transport::channel_journal::{
    ChannelJournal, ChannelOwner, SaveReport, Timing,
};
use oteryn_foundation::CancellationToken;
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::sync::Arc;
use std::time::Duration;

/// A level 9 Character with 6500 experience, its Channel and the owner of the Channel.
fn run<F>(tag: &'static str, body: F) -> TestResult
where
    F: AsyncFnOnce(&Harness, &ReconciledCharacterAuthority<'_, '_>) -> TestResult,
{
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, tag, false).await?;
        let outcome = async {
            sqlx::query(
                "INSERT INTO game_character_progression_state VALUES \
                 (encode($1,'hex')::uuid,1,9,6500,'profile-1','ruleset-1','content-1',\
                  'simulation-1','evidence-1','declaration-1','policy-1','reward-1')",
            )
            .bind(id(CHARACTER).as_slice())
            .execute(&harness.pool)
            .await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            body(&harness, &authority).await
        }
        .await;
        harness.cleanup().await?;
        outcome
    })
}

fn deadline() -> tokio::time::Instant {
    tokio::time::Instant::now() + Duration::from_secs(5)
}

pub(crate) fn rules() -> TestResult<FiniteProgressionPolicy<String, 10>> {
    const GLOBAL: [i64; 11] = [0, 100, 200, 400, 800, 1500, 2600, 4200, 6400, 9300, 13000];
    let mut thresholds = [LevelThreshold {
        level: 1,
        minimum_experience: ExactI64::new(0),
    }; 10];
    for (index, threshold) in thresholds.iter_mut().enumerate() {
        *threshold = LevelThreshold {
            level: u32::try_from(index + 1)?,
            minimum_experience: ExactI64::new(GLOBAL[index]),
        };
    }
    Ok(FiniteProgressionPolicy {
        context: context(),
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        death_policy_revision: "death-1".into(),
        declared_difference_revision: "declaration-1".into(),
        thresholds,
        terminal_exclusive_experience: ExactI64::new(GLOBAL[10]),
        death_loss_numerator: 1,
        death_loss_denominator: 1,
        death_loss_rounding: RoundingMode::Floor,
    })
}

fn session() -> TestResult<SaveSession> {
    Ok(SaveSession {
        character: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
        game_session: GameSessionId::decode(&id(SESSION)).map_err(debug)?,
        lease_generation: 1,
    })
}

fn reward(tag: u8) -> TestResult<ExperienceRewardOccurrence> {
    Ok(ExperienceRewardOccurrence::from_bytes(id(tag)).map_err(debug)?)
}

/// An empty save of the Character with the given number.
fn batch(number: u64, tag: u8) -> TestResult<ChannelBatch> {
    Ok(ChannelBatch {
        scope: scope()?,
        generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        number,
        id: ChannelBatchId::from_bytes(id(tag)).map_err(debug)?,
        rules: Some(Arc::new(rules()?)),
        characters: vec![CharacterSave::new(session()?)],
        kills: Vec::new(),
    })
}

/// Add one receipt for `amounts`, one kill each, tagged from `tag` on.
fn hunt(batch: &mut ChannelBatch, before: ExperiencePoint, tag: u8, amounts: &[i64]) -> TestResult {
    let mut rewards = Vec::new();
    for (tag, amount) in (tag + 1..).zip(amounts) {
        rewards.push((reward(tag)?, *amount));
        let mut death_key = Vec::new();
        death_key.extend_from_slice(&id(WORLD));
        death_key.extend_from_slice(&id(CHANNEL));
        death_key.extend_from_slice(&1_u64.to_be_bytes());
        death_key.extend_from_slice(&7_u32.to_be_bytes());
        death_key.extend_from_slice(&u64::from(tag).to_be_bytes());
        batch.kills.push(KillFacts {
            death_key,
            principal: session()?.character,
            creature: "rat".into(),
            base_xp: *amount,
            death_at_us: 1_700_000_000_123_456,
            shared: false,
            party: None,
            members: vec![KillMember {
                session: session()?,
                raw_share: *amount,
                shared: false,
                party: None,
                modifiers: HuntingXpModifiers {
                    prey_slot: None,
                    prey_epoch: None,
                    prey_grade: None,
                    prey_percent: 100,
                    xp_boost_percent: 0,
                    stamina_minutes: 2_520,
                    level: before.level,
                },
                reward: Some((reward(tag)?, *amount)),
            }],
            bestiary: None,
        });
    }
    batch.characters[0].experience = Some(ExperienceGroup {
        occurrence: reward(tag)?,
        before,
        after: rules()?
            .award(before, amounts.iter().sum())
            .map_err(debug)?,
        rewards,
    });
    Ok(())
}

pub(crate) fn position(sequence: u64, x: i32) -> TestResult<PositionValue> {
    Ok(PositionValue {
        write_sequence: sequence,
        record: LastPositionRecord {
            world_id: WorldId::decode(&id(WORLD)).map_err(debug)?,
            cell: LastPositionCell { x, y: 6, floor: 7 },
            coordinate_frame_digest: [1; 32],
            map_revision_digest: [2; 32],
            server_artifact_digest: [3; 32],
            vitals: LastVitals::new(90, 5),
            rest: Some([1, 2, 3, 4]),
        },
    })
}

fn conditions() -> ConditionValue {
    ConditionValue {
        taken_at: std::time::Instant::now(),
        snapshot: CharacterConditionSnapshot {
            lease_generation: 1,
            content_digest: [4; 32],
            conditions: serde_json::json!({"schema": 1, "conditions": []}),
            pve_logout_deadline: Some(std::time::Instant::now() + Duration::from_secs(30)),
            spell_cooldowns: Vec::new(),
        },
    }
}

struct Table;

impl BuildFormula for Table {
    fn required(&self, _: &str, family: usize, level: u16) -> Option<u64> {
        if family == 0 {
            return Some(100 * u64::from(level));
        }
        skill_tries_required(50, 1.1, level)
    }

    fn digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn content_revision(&self) -> &str {
        "content-1"
    }
}

fn training(tag: u8, from: u64, to: u64, stamina: (u16, u16)) -> TestResult<TrainingChange> {
    let build = |tries| {
        let mut skills = [(10, 0); 7];
        skills[2] = (10, tries);
        DurableBuildState::new("none", (0, 0), skills).map_err(debug)
    };
    Ok(TrainingChange::new(
        BuildOccurrence::from_bytes(id(tag)).map_err(debug)?,
        build(from)?,
        build(to)?,
        stamina,
        &Table,
    )
    .map_err(debug)?)
}

/// Everything a save may write, as one line.
async fn stored(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT concat_ws('|', r.character_revision, p.level, p.total_experience, \
                (SELECT count(*) FROM game_character_xp_receipts), \
                (SELECT count(*) FROM game_character_xp_receipt_rewards), \
                (SELECT count(*) FROM game_party_kill_xp_members), \
                COALESCE((SELECT concat(b.sword_tries, '/', b.stamina_minutes) \
                            FROM game_character_build_state b), '-'), \
                COALESCE((SELECT concat(l.tile_x, '/', l.health, '/', l.mana) \
                            FROM game_character_last_positions l), '-'), \
                (SELECT count(*) FROM game_character_condition_snapshots), \
                (SELECT batch_seq FROM game_channel_batches)) \
           FROM game_character_roots r JOIN game_character_progression_state p USING (character_id)",
    )
    .fetch_one(&h.pool)
    .await?)
}

const START: ExperiencePoint = ExperiencePoint {
    level: 9,
    total: 6_500,
};

fn refused(outcome: &SaveOutcome, reason: SaveRefusalReason) -> TestResult<bool> {
    let character = session()?.character;
    Ok(matches!(outcome, SaveOutcome::Refused(refusal)
        if refusal.reason == reason && refusal.characters == [character]))
}

/// The repeat of a saved save tells the same. Only its own transaction took another time.
fn assert_known(again: SaveOutcome, saved: SavedBatch) -> TestResult {
    let SaveOutcome::AlreadySaved(known) = again else {
        return Err("the save was not known".into());
    };
    let took = known.took;
    assert_eq!(known, SavedBatch { took, ..saved });
    Ok(())
}

/// A whole save lands at once over a level-up, and its resend changes no row: that is how the
/// owner settles a COMMIT without an answer.
#[test]
fn a_save_is_written_once_whatever_is_sent_again() -> TestResult {
    run("channel_batch_once", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
        assert_eq!(
            store
                .open(scope()?, generation, deadline())
                .await
                .map_err(debug)?,
            [0; SAVE_STREAMS]
        );
        let mut first = batch(1, 60)?;
        hunt(&mut first, START, 70, &[100, 2_900])?;
        first.characters[0].training = Some(training(80, 0, 12, (2_520, 2_518))?);
        first.characters[0].position = Some(position(5, 100)?);
        first.characters[0].conditions = Some(conditions());
        let first = Arc::new(first);
        let SaveOutcome::Saved(saved) = store.save(&first.clone().into(), deadline()).await else {
            return Err("the save was not written".into());
        };
        assert_eq!(saved.training.len(), 1);
        assert_eq!(saved.training[0].original_revision.get(), 2);
        assert_eq!(saved.training[0].committed_revision.get(), 3);
        let written = "3|10|9500|1|2|2|12/2518|100/90/5|1|1";
        assert_eq!(stored(h).await?, written);

        assert_known(store.save(&first.clone().into(), deadline()).await, saved)?;
        assert_eq!(stored(h).await?, written);
        // A restart of the list in the same process keeps the number.
        let mut last = [0; SAVE_STREAMS];
        last[0] = 1;
        assert_eq!(
            store
                .open(scope()?, generation, deadline())
                .await
                .map_err(debug)?,
            last
        );
        // Another save under a used number means that somebody else saves this Channel.
        assert_eq!(
            store
                .save(&Arc::new(batch(1, 61)?).into(), deadline())
                .await,
            SaveOutcome::LostRight
        );
        assert_eq!(stored(h).await?, written);

        // The two kills share one receipt of the save. Whoever settles one of them again gets
        // what that kill paid and no second award.
        let permit = SpellLanePermit::of_fresh_scope(scope()?).await?;
        let mut tx = h.pool.begin().await?;
        let owner = assert_spell_item_scope_in_transaction(
            &mut tx,
            &permit,
            &h.root,
            authority,
            &h.node,
            scope()?,
            1,
        )
        .await
        .map_err(debug)?;
        for (kill, paid) in first.kills.iter().zip([100, 2_900]) {
            let settled = reconcile_in_transaction(
                &mut tx,
                &owner,
                &kill.death_key,
                kill.principal,
                &kill.creature,
                kill.base_xp,
                (1_700_000_000_123, 1_700_000_000_123_456),
            )
            .await
            .map_err(debug)?
            .ok_or("the kill has no receipt")?;
            assert_eq!(settled.len(), 1);
            assert_eq!(settled[0].character, kill.principal);
            assert_eq!(settled[0].gained, paid);
            assert!(matches!(
                settled[0].xp,
                Some(ExperienceCommitOutcome::AlreadyCommitted(_))
            ));
        }
        tx.rollback().await?;
        assert_eq!(stored(h).await?, written);
        Ok(())
    })
}

/// Four kills of one race whose Bestiary entry is complete after the third. Each counted kill has
/// a receipt of its own, and the direct writer finds the same one.
#[test]
fn bestiary_kills_of_a_save_count_once() -> TestResult {
    run("channel_batch_bestiary", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
        store
            .open(scope()?, generation, deadline())
            .await
            .map_err(debug)?;
        let race = BestiaryRace::new("oteryn:creature.rat", "definition-r1", vec![1, 2, 3])
            .map_err(debug)?;
        let occurrence = |tag: u8| BestiaryKillOccurrence::from_bytes(id(tag)).map_err(debug);
        let mut first = batch(1, 60)?;
        hunt(&mut first, START, 70, &[1, 1, 1, 1])?;
        for (tag, kill) in (71..).zip(&mut first.kills) {
            kill.bestiary = Some(BestiaryCredit::of(
                occurrence(tag)?,
                &race,
                &BountyTalismanSnapshot::default(),
            ));
        }
        let first = Arc::new(first);
        let SaveOutcome::Saved(saved) = store.save(&first.clone().into(), deadline()).await else {
            return Err("the save was not written".into());
        };
        assert_eq!(saved.completed, [session()?.character]);
        // One step for the experience and one for each counted kill.
        let counted = async || -> TestResult<(String, i64, i64, i64)> {
            Ok(sqlx::query_as(
                "SELECT r.character_revision::text, b.kill_count, \
                        (SELECT count(*) FROM game_character_bestiary_kill_receipts), \
                        (SELECT count(*) FROM game_character_bestiary_kill_receipts k \
                          WHERE k.kill_count_after = k.kill_count_before + 1 \
                            AND k.committed_character_revision = k.kill_count_after + 2) \
                   FROM game_character_roots r \
                   JOIN game_character_bestiary_progress b USING (character_id)",
            )
            .fetch_one(&h.pool)
            .await?)
        };
        assert_eq!(counted().await?, ("5".to_owned(), 3, 3, 3));
        assert_known(store.save(&first.clone().into(), deadline()).await, saved)?;
        assert_eq!(counted().await?, ("5".to_owned(), 3, 3, 3));

        let settled = h
            .root
            .commit_bestiary_kill(
                authority,
                &h.node,
                fence(5)?,
                BestiaryKillRequest {
                    occurrence: occurrence(72)?,
                    race,
                    context: context(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                },
            )
            .await
            .map_err(debug)?;
        assert!(
            matches!(&settled, BestiaryKillOutcome::AlreadyCommitted(kill)
                if (kill.kill_count_before, kill.kill_count_after) == (1, 2)),
            "{settled:?}"
        );
        assert_eq!(counted().await?, ("5".to_owned(), 3, 3, 3));
        Ok(())
    })
}

/// A save whose play did not start from the stored values writes nothing, not even its number.
/// An older position never covers one that was written at once after it.
#[test]
fn a_save_never_covers_newer_values() -> TestResult {
    run("channel_batch_newer", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
        store
            .open(scope()?, generation, deadline())
            .await
            .map_err(debug)?;
        let at_once = h
            .root
            .write_character_last_position(
                authority,
                &h.node,
                fence(1)?,
                9,
                position(9, 200)?.record,
            )
            .await
            .map_err(debug)?;
        assert_eq!(at_once, LastPositionWrite::Written);

        let mut late = batch(1, 60)?;
        let wrong = ExperiencePoint {
            level: 9,
            total: 6_501,
        };
        hunt(&mut late, wrong, 70, &[10])?;
        let outcome = store.save(&Arc::new(late).into(), deadline()).await;
        assert!(
            refused(&outcome, SaveRefusalReason::ValuesChanged)?,
            "{outcome:?}"
        );
        let mut late = batch(1, 61)?;
        late.characters[0].training = Some(training(80, 3, 12, (2_520, 2_520))?);
        let outcome = store.save(&Arc::new(late).into(), deadline()).await;
        assert!(
            refused(&outcome, SaveRefusalReason::ValuesChanged)?,
            "{outcome:?}"
        );
        assert_eq!(stored(h).await?, "1|9|6500|0|0|0|-|200/90/5|0|0");

        let mut older = batch(1, 62)?;
        older.characters[0].position = Some(position(8, 100)?);
        assert!(matches!(
            store.save(&Arc::new(older).into(), deadline()).await,
            SaveOutcome::Saved(_)
        ));
        assert_eq!(stored(h).await?, "1|9|6500|0|0|0|-|200/90/5|0|1");

        // The Character died after the values were taken. Its death ended every condition and
        // decided the place, so neither comes back.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_pending_respawns \
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)",
        )
        .bind(session()?.character.as_bytes().as_slice())
        .bind(id(90).as_slice())
        .bind([1_u8].as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let mut late = batch(2, 63)?;
        late.characters[0].position = Some(position(10, 300)?);
        late.characters[0].conditions = Some(conditions());
        assert!(matches!(
            store.save(&Arc::new(late).into(), deadline()).await,
            SaveOutcome::Saved(_)
        ));
        assert_eq!(stored(h).await?, "1|9|6500|0|0|0|-|200/90/5|0|2");
        Ok(())
    })
}

/// Two sessions of one Character: the save of the earlier one is refused by lease, by session
/// and by scope generation, and names the Character. A reconnect alone does not end the play.
/// Conditions that were taken early and written late carry the time they were taken, so the later
/// picture without conditions, taken before that write, still clears them.
#[test]
fn a_clear_taken_before_a_late_write_still_clears() -> TestResult {
    run("channel_batch_clear", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        store
            .open(
                scope()?,
                ScopeOwnershipGeneration::new(1).map_err(debug)?,
                deadline(),
            )
            .await
            .map_err(debug)?;
        let mut poisoned = conditions();
        poisoned.snapshot.conditions =
            serde_json::json!({"schema": 1, "conditions": [{"kind": "poison"}]});
        tokio::time::sleep(Duration::from_millis(20)).await;
        let clear = conditions();
        tokio::time::sleep(Duration::from_millis(20)).await;
        for (number, tag, value, left) in [(1, 64, poisoned, 1), (2, 65, clear, 0)] {
            let mut save = batch(number, tag)?;
            save.characters[0].conditions = Some(value);
            assert!(matches!(
                store.save(&Arc::new(save).into(), deadline()).await,
                SaveOutcome::Saved(_)
            ));
            let stored: i32 = sqlx::query_scalar(
                "SELECT jsonb_array_length(snapshot -> 'conditions') \
                   FROM game_character_condition_snapshots \
                  WHERE character_id = encode($1,'hex')::uuid",
            )
            .bind(session()?.character.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stored, left, "save {number}");
        }
        Ok(())
    })
}

#[test]
fn an_ended_session_writes_nothing() -> TestResult {
    run("channel_batch_session", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
        store
            .open(scope()?, generation, deadline())
            .await
            .map_err(debug)?;
        sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation = 2")
            .execute(&h.pool)
            .await?;
        let mut reconnected = batch(1, 60)?;
        hunt(&mut reconnected, START, 70, &[100])?;
        assert!(matches!(
            store.save(&Arc::new(reconnected).into(), deadline()).await,
            SaveOutcome::Saved(_)
        ));
        let written = "2|9|6600|1|1|1|-|-|0|1";
        assert_eq!(stored(h).await?, written);

        let next = |tag: u8, session: SaveSession| -> TestResult<Arc<ChannelBatch>> {
            let mut batch = batch(2, tag)?;
            batch.characters[0] = CharacterSave::new(session);
            batch.characters[0].position = Some(position(20, 300)?);
            Ok(Arc::new(batch))
        };
        let mut lease = session()?;
        lease.lease_generation = 2;
        let mut other = session()?;
        other.game_session = GameSessionId::decode(&id(51)).map_err(debug)?;
        for (tag, stale) in [(61, lease), (62, other)] {
            let outcome = store.save(&next(tag, stale)?.into(), deadline()).await;
            assert!(
                refused(&outcome, SaveRefusalReason::SessionEnded)?,
                "{outcome:?}"
            );
        }
        // The session itself ends, as at a takeover.
        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state = 3")
            .execute(&h.pool)
            .await?;
        let outcome = store.save(&next(63, session()?)?.into(), deadline()).await;
        assert!(
            refused(&outcome, SaveRefusalReason::SessionEnded)?,
            "{outcome:?}"
        );
        // An owner of another generation has no number to go on from.
        let mut foreign = batch(2, 64)?;
        foreign.generation = ScopeOwnershipGeneration::new(2).map_err(debug)?;
        assert_eq!(
            store.save(&Arc::new(foreign).into(), deadline()).await,
            SaveOutcome::LostRight
        );
        assert_eq!(stored(h).await?, written);
        Ok(())
    })
}

/// PostgreSQL answers a COMMIT with a passing failure and rolls it back. The same save with the
/// same ids is then sent again and is written once; it is never refused and never unknown.
#[test]
fn a_passing_failure_of_the_commit_repeats_the_same_save() -> TestResult {
    run("channel_batch_commit_failure", async |h, authority| {
        let store = DurableChannelStore::new(&h.root, authority, &h.node);
        let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
        store
            .open(scope()?, generation, deadline())
            .await
            .map_err(debug)?;
        // A sequence keeps its value over a rollback, so each failure is raised once.
        sqlx::raw_sql(
            "CREATE SEQUENCE probe_commit; \
             CREATE FUNCTION probe_commit() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$ \
             DECLARE v_code TEXT := (ARRAY['40001', NULL, '40P01', NULL, '55P03', NULL])\
                                    [nextval('probe_commit')]; \
             BEGIN IF v_code IS NOT NULL THEN RAISE EXCEPTION 'probe' USING ERRCODE = v_code; \
             END IF; RETURN NULL; END $$; \
             CREATE CONSTRAINT TRIGGER probe_commit AFTER INSERT OR UPDATE \
                 ON game_character_last_positions DEFERRABLE INITIALLY DEFERRED \
                 FOR EACH ROW EXECUTE FUNCTION probe_commit()",
        )
        .execute(&h.pool)
        .await?;
        for (number, code) in [(1_u64, "40001"), (2, "40P01"), (3, "55P03")] {
            let before = stored(h).await?;
            let mut value = batch(number, 60 + u8::try_from(number)?)?;
            value.characters[0].position = Some(position(number, 100 + i32::try_from(number)?)?);
            let value = Arc::new(value);
            assert_eq!(
                store.save(&value.clone().into(), deadline()).await,
                SaveOutcome::Retry,
                "{code}"
            );
            assert_eq!(stored(h).await?, before, "{code} wrote nothing");
            assert!(
                matches!(
                    store.save(&value.clone().into(), deadline()).await,
                    SaveOutcome::Saved(_)
                ),
                "{code}"
            );
            assert!(
                matches!(
                    store.save(&value.into(), deadline()).await,
                    SaveOutcome::AlreadySaved(_)
                ),
                "{code}"
            );
            assert!(stored(h).await?.ends_with(&format!("|{number}")));
        }
        Ok(())
    })
}

/// Nothing new to record, and no save of this owner may be refused.
struct Resting;

impl ChannelOwner for Resting {
    async fn collect(&self, _: &ChannelJournal) {}

    fn report(&self, report: SaveReport) {
        assert!(
            !matches!(report, SaveReport::Dropped { .. }),
            "refused: {report:?}"
        );
    }
}

/// Two shots of tries wait in the list when the session ends. The first round loses the answer
/// of the COMMIT that opens the list, the second one that of the save. Each round is one receipt
/// and one step of the Character, and the next one continues it.
#[test]
fn training_without_an_answer_is_saved_once_postgres() -> TestResult {
    run("channel_batch_training_lost", async |h, authority| {
        let rounds = [
            (0, 80, [0, 5, 12], 2_520, "2|9|6500|0|0|0|12/2518|-|0|1"),
            (1, 90, [12, 15, 20], 2_518, "3|9|6500|0|0|0|20/2516|-|0|2"),
        ];
        for (lost, tag, [from, half, to], minutes, written) in rounds {
            let journal = ChannelJournal::new(
                true,
                scope()?,
                ScopeOwnershipGeneration::new(1).map_err(debug)?,
                Some(Arc::new(rules()?)),
                Timing::default(),
            );
            for change in [
                training(tag, from, half, (minutes, minutes - 1))?,
                training(tag + 1, half, to, (minutes - 1, minutes - 2))?,
            ] {
                journal.record_training(session()?, change).map_err(debug)?;
            }
            let store = DurableChannelStore::new(&h.root, authority, &h.node);
            let (sequencer, stop) = (CharacterRevisionSequencer::new(), CancellationToken::new());
            let play = async {
                let until = tokio::time::Instant::now() + Duration::from_secs(20);
                tokio::select! {
                    biased;
                    left = journal.leave(session()?, until) => {
                        left.map_err(debug)?.released(session()?);
                        Ok::<(), Box<dyn std::error::Error>>(())
                    }
                    end = journal.run(&store, &Resting, &sequencer, &stop) => {
                        Err(format!("the saver ended with {end:?}").into())
                    }
                }
            };
            let (left, reached): (TestResult, bool) =
                with_single_stalled_commit_response(lost, play).await;
            left?;
            assert!(reached, "no COMMIT was answered late");
            h.root.await_ready().await?;
            assert_eq!(stored(h).await?, written);
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_build_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(receipts, i64::try_from(lost)? + 1);
        }
        Ok(())
    })
}
