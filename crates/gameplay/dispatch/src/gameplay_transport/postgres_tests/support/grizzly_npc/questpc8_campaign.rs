use super::super::killing_in_the_name_of_journey_fixtures::{journal_at, relog};
use super::*;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::cell::Cell;
use std::time::Duration;

use crate::foundation::{CommandId, CommandRef, ExactActorRef, MovementLocalPosition};

use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink};

use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Part {
    FirstRound = 1,
    SecondRound,
    ThirdRound,
    HydraProgress,
    HydraCompletion,
    Journey,
}

thread_local! {
    static CAMPAIGN_PART: Cell<Option<Part>> = const { Cell::new(None) };
}

pub(in super::super) fn run_part(part: Part) -> TestResult {
    // The existing Grizzly scenario constructs and polls the fixture on this thread.
    CAMPAIGN_PART.set(Some(part));
    super::scenario(5)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    journal: &QuestLogContent,
) -> TestResult {
    let part = CAMPAIGN_PART.take().ok_or("hunting campaign part")?;
    {
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native campaign content")?;
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
    }
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "campaign fence")?
        .ok_or("campaign fence")?;
    let starts_fresh = matches!(part, Part::FirstRound | Part::Journey);
    if starts_fresh {
        assert!(owner.track_restored(
            admitted.game_session_id,
            actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence
        ));
        assert!(
            owner
                .final_last_position(admitted.game_session_id, actor)
                .await
                .is_some(),
            "boss visit cleanup needs the normal last-position owner"
        );
    } else if !owner.track_restored(
        admitted.game_session_id,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ) {
        return Err("boss visit restoration failed".into());
    }
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("hunter")?)
        .map_err(debug)?
        .position();
    let mut command = admitted.continuity.next_command_id - 1;
    let (race, _) = crate::content::canonical_bestiary_difficulties(
        super::super::character_title_sources_fixtures::source_limits(),
    )?
    .into_iter()
    .find(|(race, _)| race.key() == "oteryn:creature.bane_of_light")
    .ok_or("Bane of Light Bestiary entry")?;
    if starts_fresh {
        assert_eq!(race.kill_thresholds(), [2, 3, 5]);
    }
    hunt_with_decay(
        owner,
        admitted,
        race.key(),
        5,
        command,
        Some(h),
        HunterRefresh::OncePerHunt,
    )
    .await?;
    if starts_fresh {
        let permit: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/hunting_permit'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(permit, 1);

        let initial_experience = experience(h).await?;
        say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
        assert_eq!(experience(h).await?, initial_experience);
        assert_eq!(campaign_receipts(h).await?, 0);
        journal_at(owner, admitted, journal, 1).await?;
    }

    let round = match part {
        Part::FirstRound => 0,
        Part::SecondRound => 1,
        Part::ThirdRound => 2,
        Part::HydraProgress | Part::HydraCompletion | Part::Journey => 3,
    };
    for repetition in 0..=round.min(2) {
        let verify = repetition == round || part == Part::Journey;
        for (task, name, boss) in [(1, "crocodiles", 1), (4, "carniphilas", 3)] {
            say(owner, admitted, npc, &mut command, &["hi", name, "yes"]).await?;
            let source = quest::task(u8::try_from(task)?).ok_or("native task")?;
            if verify {
                assert_eq!(
                    value(owner, authority, quest::QUEST_STORAGE_BASE + task).await?,
                    1
                );
                assert_eq!(source.required, if task == 1 { 300 } else { 150 });
                let kills = if part == Part::Journey && repetition > 0 {
                    // A repeat resets the same character's counter. SecondRound and
                    // ThirdRound earn the whole repeat hunts live; here the last kill
                    // is live, so that the journey fits its time limit.
                    assert_eq!(
                        value(owner, authority, quest::KILL_COUNTER_BASE + task).await?,
                        0
                    );
                    let earlier = source.required - 1;
                    seed_prior_hunt(h, owner, admitted, task, repetition, earlier).await?;
                    1
                } else {
                    u32::try_from(source.required)?
                };
                let hunt_xp = experience(h).await?;
                hunt_with_decay(
                    owner,
                    admitted,
                    source.creatures[0].key.as_str(),
                    kills,
                    command,
                    Some(h),
                    HunterRefresh::OncePerHunt,
                )
                .await?;
                assert_eq!(
                    value(owner, authority, quest::KILL_COUNTER_BASE + task).await?,
                    source.required
                );
                if task == 1 {
                    assert!(experience(h).await? > hunt_xp);
                    if repetition == 0 {
                        let count: i64 = sqlx::query_scalar("SELECT kill_count FROM game_character_bestiary_progress WHERE character_id=encode($1,'hex')::uuid AND race_key=$2")
                            .bind(id(41).as_slice()).bind(&source.creatures[0].key).fetch_one(&h.pool).await?;
                        assert_eq!(count, source.required);
                    }
                }
                journal_count(owner, admitted, journal, &source.name, source.required).await?;
                let before_xp = experience(h).await?;
                say(owner, admitted, npc, &mut command, &["hi", "tasks"]).await?;
                assert_eq!(
                    experience(h).await? - before_xp,
                    source.experience.ok_or("task XP")?
                );
                assert_eq!(
                    value(owner, authority, quest::REPEAT_STORAGE_BASE + task).await?,
                    i64::from(repetition + 1)
                );
                eprintln!(
                    "HUNTING_CAMPAIGN task={task} repetition={} kills={}",
                    repetition + 1,
                    source.required
                );
            } else {
                seed_prior_hunt(h, owner, admitted, task, repetition, source.required).await?;
                say(owner, admitted, npc, &mut command, &["hi", "tasks"]).await?;
            }
            let hunt_phase = if task == 1 { 2 } else { 5 };
            if part == Part::Journey && repetition == 0 {
                journal_at(owner, admitted, journal, hunt_phase).await?;
            }
            // A repeat turn-in re-arms a reported boss, so the completion journal needs
            // the boss hunted and reported after every round.
            if repetition == 0 || matches!(part, Part::HydraCompletion | Part::Journey) {
                defeat_boss(owner, admitted, h, authority, boss, &mut command, verify).await?;
                if part == Part::Journey && repetition == 0 {
                    journal_at(owner, admitted, journal, hunt_phase + 1).await?;
                }
                teleport(owner, admitted, origin).await?;
                say(owner, admitted, npc, &mut command, &["hi", "report"]).await?;
                if verify {
                    assert_eq!(
                        value(owner, authority, quest::boss(boss).ok_or("boss")?.storage).await?,
                        3
                    );
                }
                if part == Part::Journey {
                    let phase = if repetition == 0 && task == 1 { 4 } else { 6 };
                    journal_at(owner, admitted, journal, phase).await?;
                }
            }
        }
    }
    match part {
        Part::FirstRound | Part::SecondRound => return Ok(()),
        Part::ThirdRound => {
            // The chosen next-rank milestone cannot bypass the source ten-point gate.
            assert_eq!(value(owner, authority, quest::POINTS_STORAGE).await?, 12);
            say(owner, admitted, npc, &mut command, &["hi", "promotion"]).await?;
            assert_eq!(value(owner, authority, quest::PROMOTION_STORAGE).await?, 0);
            // Rank alone cannot replace the missing immutable victory/report evidence.
            // An incomplete ordered campaign answers with its objectives, without a grant.
            let early_xp = experience(h).await?;
            say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
            assert_eq!(experience(h).await?, early_xp);
            assert_eq!(campaign_receipts(h).await?, 0);
            let early_phase: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
                .bind(id(41).as_slice()).bind(quest::campaign::PHASE).fetch_one(&h.pool).await?;
            assert_eq!(
                early_phase, 7,
                "a premature claim cannot advance chosen progress"
            );
            return Ok(());
        }
        // Replay the promotion to reach phase 7 and earn the Huntsman achievement.
        Part::HydraProgress | Part::HydraCompletion | Part::Journey => {
            say(owner, admitted, npc, &mut command, &["hi", "promotion"]).await?;
        }
    }

    journal_at(owner, admitted, journal, 7).await?;

    // Level 130 is an external eligibility condition. Establish it with the
    // actual XP owner, never by changing a stored level or bypassing the guard.
    level_130(owner, admitted).await?;
    say(owner, admitted, npc, &mut command, &["hi", "hydras", "yes"]).await?;
    assert_eq!(
        value(owner, authority, quest::QUEST_STORAGE_BASE + 32).await?,
        1
    );
    const HYDRA: &str = "oteryn:creature.hydra";
    const HYDRA_TOTAL: u32 = 650;
    const HYDRA_CHECKPOINT: u32 = HYDRA_TOTAL / 2;
    let hydra_kill_track = quest::KILL_COUNTER_BASE + 32;
    let hydra = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native campaign content")?
        .reward_table()
        .row(HYDRA)
        .map_err(debug)?;
    let race = hydra.race.as_ref().ok_or("Hydra Bestiary race")?;
    assert_eq!(race.kill_thresholds(), [50, 500, 1000]);
    let checkpoint_award = hydra_experience(h, owner, admitted, hydra.xp_amount.get()).await?
        * i64::from(HYDRA_CHECKPOINT);
    let checkpoint_experience = experience(h).await? + checkpoint_award;
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("Hydra progression policy")?;
    let checkpoint_level = binding
        .policy
        .thresholds
        .iter()
        .rev()
        .find(|row| row.minimum_experience.get() <= checkpoint_experience)
        .ok_or("Hydra checkpoint level")?
        .level;
    if part == Part::HydraCompletion {
        // Seed the Bestiary receipts and their revisions before awarding the
        // hunt XP through the normal progression owner.
        super::super::character_title_sources_fixtures::seed_bestiary_kill_history(
            h,
            [(race, HYDRA_CHECKPOINT)],
        )
        .await?;
        let checkpoint = i64::from(HYDRA_CHECKPOINT);
        super::super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_with_experience(
            h,
            owner,
            admitted,
            &[
                (quest::storage_track(hydra_kill_track), checkpoint),
                (quest::campaign::COUNT.into(), checkpoint),
            ],
            206,
            checkpoint_award,
        )
        .await?;
        assert_hydra_checkpoint(
            h,
            race,
            HYDRA_CHECKPOINT,
            checkpoint_experience,
            checkpoint_level,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
    }
    hunt_with_decay(
        owner,
        admitted,
        HYDRA,
        if part == Part::Journey {
            HYDRA_TOTAL
        } else if part == Part::HydraProgress {
            HYDRA_CHECKPOINT
        } else {
            HYDRA_TOTAL - HYDRA_CHECKPOINT
        },
        command,
        Some(h),
        HunterRefresh::OncePerHunt,
    )
    .await?;
    if part == Part::HydraProgress {
        let checkpoint = i64::from(HYDRA_CHECKPOINT);
        assert_eq!(value(owner, authority, hydra_kill_track).await?, checkpoint);
        let campaign_count: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(id(41).as_slice()).bind(quest::campaign::COUNT).fetch_one(&h.pool).await?;
        assert_eq!(campaign_count, checkpoint);
        assert_hydra_checkpoint(
            h,
            race,
            HYDRA_CHECKPOINT,
            checkpoint_experience,
            checkpoint_level,
        )
        .await?;
        return Ok(());
    }
    assert_eq!(value(owner, authority, hydra_kill_track).await?, 650);
    let bestiary_kills = bestiary_kills(h, race.key()).await?;
    assert_eq!(bestiary_kills, HYDRA_TOTAL);
    assert_eq!(
        oteryn_gameplay_progression::bestiary::bestiary_stage(race, bestiary_kills).get(),
        2
    );
    let milestone: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_bestiary_kill_receipts
         WHERE character_id=encode($1,'hex')::uuid AND race_key=$2
           AND kill_count_before=499 AND kill_count_after=500",
    )
    .bind(id(41).as_slice())
    .bind(race.key())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(milestone, 1);
    journal_count(owner, admitted, journal, "Hydras", 650).await?;
    journal_at(owner, admitted, journal, 8).await?;
    eprintln!("HUNTING_CAMPAIGN hydras=650 journal_verified=true");
    let before_xp = experience(h).await?;
    say(owner, admitted, npc, &mut command, &["hi", "tasks"]).await?;
    assert_eq!(experience(h).await? - before_xp, 30_000);
    defeat_boss(owner, admitted, h, authority, 19, &mut command, true).await?;
    journal_at(owner, admitted, journal, 9).await?;
    teleport(owner, admitted, origin).await?;
    say(owner, admitted, npc, &mut command, &["hi", "report"]).await?;
    assert_eq!(
        value(owner, authority, quest::boss(19).ok_or("Many")?.storage).await?,
        3
    );
    assert_eq!(value(owner, authority, quest::POINTS_STORAGE).await?, 18);
    journal_at(owner, admitted, journal, 10).await?;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    let before_xp = experience(h).await?;
    // An extra report does not earn another achievement or another boss reward.
    say(owner, admitted, npc, &mut command, &["hi", "report"]).await?;
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(after, before);
    assert_eq!(experience(h).await?, before_xp);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 6",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        achievements,
        [
            "oteryn:achievement/blood_red_snapper",
            "oteryn:achievement/hunting_permit",
            "oteryn:achievement/huntsman",
            "oteryn:achievement/one_less",
            "oteryn:achievement/rootless_behaviour",
        ]
    );
    let before_campaign_xp = experience(h).await?;
    eprintln!("QUESTPC8_CAMPAIGN POSTGRES_FINAL_PAYOUT_CHECK");
    command += 1;
    let greeting = command;
    command += 1;
    wire::talk_refused(
        owner,
        admitted,
        npc,
        &[(greeting, "hi"), (command, "campaign")],
    )
    .await?;
    assert_eq!(
        experience(h).await?,
        before_campaign_xp,
        "missing backpack refuses the complete reward transaction"
    );
    let phase: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(id(41).as_slice()).bind(quest::campaign::PHASE).fetch_one(&h.pool).await?;
    assert_eq!(phase, 10, "failed delivery cannot complete the campaign");
    super::super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
    assert_eq!(
        experience(h).await? - before_campaign_xp,
        10_000,
        "the complete chosen campaign owes its authored XP exactly once"
    );
    let minted: (String, i64, bool) = sqlx::query_as("SELECT i.definition_production_key,m.quantity,m.created_xact_id=q.created_xact_id FROM game_reward_claim_mint_receipts m JOIN game_item_instances i USING(item_instance_id) JOIN game_character_quest_receipts q ON q.character_id=m.character_id AND q.cause_id=m.game_session_id AND q.cause_ordinal=m.command_id AND q.transition_key=m.claim_production_key WHERE q.character_id=encode($1,'hex')::uuid AND q.transition_key=$2")
        .bind(id(41).as_slice()).bind("oteryn:quest-reward/chosen/hunting-campaign").fetch_one(&h.pool).await?;
    assert_eq!(
        minted,
        ("oteryn:item.tibia.i3035".into(), 50, true),
        "exact 5,000 gold value (50 platinum) shares the completion transaction"
    );
    let completed: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(id(41).as_slice()).bind(quest::QUEST).fetch_one(&h.pool).await?;
    assert!(completed);
    journal_at(owner, admitted, journal, 11).await?;
    say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
    assert_eq!(
        experience(h).await? - before_campaign_xp,
        10_000,
        "fresh-command replay grants no XP twice"
    );
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&admitted.game_session_id);
    owner.admit_quest_session(admitted).await;
    say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
    assert_eq!(experience(h).await? - before_campaign_xp, 10_000);
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
    )
    .bind("oteryn:quest-reward/chosen/hunting-campaign")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        receipts, 1,
        "fresh-command replay cannot mint currency twice"
    );
    if part == Part::Journey {
        relog(owner, *admitted, npc, h, journal).await?;
    }
    Ok(())
}

async fn hydra_experience(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    base: i64,
) -> TestResult<i64> {
    use oteryn_gameplay_foundation::scheduled_events::{current_rates, scale_gain};

    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let (premium, live_stamina) = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("hunting XP state")?;
        (
            state.hunting_premium_current(owner.owner_now().get()),
            states.live_stamina(actor, admitted.game_session_id),
        )
    };
    let durable_stamina: Option<i32> = sqlx::query_scalar(
        "SELECT stamina_minutes FROM game_character_build_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    let durable_stamina = durable_stamina.unwrap_or(2520);
    let stamina = live_stamina.map_or(durable_stamina, |live| durable_stamina.min(i32::from(live)));
    // Only the hunter contributes damage. This fixture has no XP boosts, Prey,
    // Animus mastery, or world buff. The level-130 hunter gets no low-level bonus.
    let share = i64::try_from(scale_gain(u64::try_from(base)?, current_rates().experience))?;
    oteryn_gameplay_characters::hunting_experience::hunting_experience(
        share, 0, 0, stamina, premium, 130,
    )
    .map_err(|error| format!("Hydra hunting experience: {error:?}").into())
}

async fn bestiary_kills(h: &Harness, race_key: &str) -> TestResult<u32> {
    let count: i64 = sqlx::query_scalar(
        "SELECT kill_count FROM game_character_bestiary_progress
         WHERE character_id=encode($1,'hex')::uuid AND race_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(race_key)
    .fetch_one(&h.pool)
    .await?;
    Ok(u32::try_from(count)?)
}

async fn assert_hydra_checkpoint(
    h: &Harness,
    race: &crate::domain::bestiary::BestiaryRace,
    kills: u32,
    experience: i64,
    level: u32,
) -> TestResult {
    let bestiary_kills = bestiary_kills(h, race.key()).await?;
    assert_eq!(bestiary_kills, kills);
    assert_eq!(
        oteryn_gameplay_progression::bestiary::bestiary_stage(race, bestiary_kills).get(),
        1
    );
    let progression: (i64, i64) = sqlx::query_as(
        "SELECT total_experience,level FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(progression, (experience, i64::from(level)));
    Ok(())
}

async fn seed_prior_hunt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    task: u32,
    repetition: i32,
    kills: i64,
) -> TestResult {
    // In the first round the last deaths advance the chosen campaign to phase 2 or 5 and
    // reset COUNT to 0. Repeat hunts leave the chosen campaign unchanged.
    // Real completions and boss reports leave repeat counts 1/2/3 for both tasks,
    // 4/8/12 points and phase 6 (7 after promotion). Snapper and Deathbine reach
    // storage 3 after each report. Repeat turn-ins make their portals available again.
    let (phase, occurrence) = if task == 1 { (2, 0) } else { (5, 1) };
    let mut tracks = vec![(quest::storage_track(quest::KILL_COUNTER_BASE + task), kills)];
    if repetition == 0 {
        tracks.push((quest::campaign::PHASE.into(), phase));
        tracks.push((quest::campaign::COUNT.into(), 0));
    }
    super::super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &tracks,
        200 + u8::try_from(repetition)? * 2 + occurrence,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn journal_count(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    journal: &QuestLogContent,
    name: &str,
    count: i64,
) -> TestResult {
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(
            admitted.runtime_actor.ok_or("hunter")?,
            admitted.game_session_id,
            None,
        )
        .await
    else {
        return Err("campaign journal unavailable".into());
    };
    let index = journal
        .active()
        .quests()
        .iter()
        .position(|entry| entry.key == quest::QUEST)
        .ok_or("hunting journal")?;
    let line = journal
        .line(source.copy.as_ref(), u32::try_from(index)?)
        .ok_or("listed hunting campaign")?;
    assert!(
        line.missions
            .iter()
            .any(|mission| mission.name == format!("Paw and Fur: {name}")
                && mission.text.contains(&format!("{count}/{count}"))),
        "{name} journal must observe every actual death"
    );
    Ok(())
}

async fn say(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    command: &mut u64,
    words: &[&str],
) -> TestResult {
    let mut commands: Vec<_> = words
        .iter()
        .map(|word| {
            *command += 1;
            (*command, *word)
        })
        .collect();
    if let Some(last) = commands.last().copied() {
        commands.push(last);
    }
    wire::talk(owner, admitted, npc, &commands).await
}

pub(in super::super) async fn hunt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    count: u32,
    command: u64,
) -> TestResult {
    hunt_with_decay(
        owner,
        admitted,
        creature,
        count,
        command,
        None,
        HunterRefresh::BeforeEachKill,
    )
    .await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HunterRefresh {
    OncePerHunt,
    BeforeEachKill,
}

async fn hunt_with_decay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    count: u32,
    command: u64,
    decay_fixture: Option<&Harness>,
    refresh: HunterRefresh,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    // Crystal's death hook reads the live party and task storage. This hunt
    // keeps one hunter and party, and the real settle publishes each new credit.
    // Establish the fixture's live projections once before the first death.
    if refresh == HunterRefresh::OncePerHunt {
        refresh_hunter(owner, admitted, actor).await;
    }
    // Leave room for bosses and other live Ground corpses in the same scope.
    const CORPSE_BATCH: usize =
        crate::durability::item_decay_retire::COMBAT01_CORPSES_PER_SCOPE / 4;
    let mut corpses = Vec::with_capacity(CORPSE_BATCH);
    for index in 0..count {
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let position = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let health = runtime
                .companion_policy(creature)
                .map_err(|error| format!("campaign creature policy {creature}: {error:?}"))?
                .maximum_health;
            let target = runtime
                .admit_encounter_actor(
                    creature,
                    health,
                    MovementLocalPosition {
                        x: position.x + 1,
                        ..position
                    },
                )
                .map_err(debug)?;
            runtime
                .install_creature_policy(target, creature)
                .map_err(debug)?;
            target
        };
        if refresh == HunterRefresh::BeforeEachKill {
            refresh_hunter(owner, admitted, actor).await;
        }
        record_lethal(
            owner,
            admitted,
            target,
            creature,
            command,
            u16::try_from(index + 1)?,
        )
        .await?;
        drain_lethal(owner, admitted).await?;
        let corpse = {
            let mut runtime = owner.runtime.lock().await;
            assert!(!runtime.corpse_projection_pinned(target));
            let corpse = runtime
                .visible_corpses()
                .into_iter()
                .find(|corpse| corpse.identity == target.corpse_identity())
                .map(|corpse| {
                    if creature == "oteryn:creature.crocodile" {
                        assert_eq!(corpse.item.production_key, "oteryn:item.tibia.i6046");
                    }
                    corpse.item.item_instance_id
                });
            runtime.remove_encounter_actor(target).map_err(debug)?;
            corpse
        };
        if let Some(h) = decay_fixture {
            let corpse = corpse.ok_or("hunted native corpse")?;
            // COMBAT01 admits 64 live corpses per scope. Drive the real stage
            // and retirement owners between these accelerated fixture kills.
            corpses.push(corpse);
            if corpses.len() == CORPSE_BATCH || index + 1 == count {
                super::super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &corpses)
                    .await?;
                corpses.clear();
            }
        }
    }
    Ok(())
}

pub(in super::super) async fn lethal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
    swing: u16,
) -> TestResult {
    queue_lethal(owner, admitted, target, creature, command, swing).await?;
    drain_lethal(owner, admitted).await
}

pub(in super::super) async fn drain_lethal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let mut outcome = owner.drain_kill_rewards(admitted.game_session_id).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while outcome != DrainOutcome::Drained && tokio::time::Instant::now() < deadline {
        // A deferred pass keeps the original death queued: another task can hold the holder for
        // as long as its transaction takes. Restore the test holder if the pass retired it, then
        // drain that same death.
        owner.root.await_ready().await?;
        tokio::time::sleep(Duration::from_millis(20)).await;
        outcome = owner.drain_kill_rewards(admitted.game_session_id).await;
    }
    assert_eq!(outcome, DrainOutcome::Drained);
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );
    Ok(())
}

pub(in super::super) async fn queue_lethal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
    swing: u16,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    refresh_hunter(owner, admitted, actor).await;
    record_lethal(owner, admitted, target, creature, command, swing).await
}

async fn refresh_hunter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    actor: ExactActorRef,
) {
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .refresh_source_party_presence(actor, admitted.game_session_id)
            .await
    );
}

async fn record_lethal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
    swing: u16,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    {
        let mut runtime = owner.runtime.lock().await;
        assert!(
            runtime
                .cached_world_party(actor, admitted.game_session_id)
                .map_err(debug)?
                .is_some(),
            "the lethal turn must have the hunter's live party projection"
        );
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(debug)?;
        let health = runtime.companion_snapshot(target).map_err(debug)?.health;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_swing_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                ),
                swing,
                crate::foundation::OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: admitted.game_session_id.as_bytes(),
                    binding: b"questpc8-hunting-campaign",
                    damage: health,
                },
            )
            .map_err(debug)?;
        // Duplicate lethal notification must retain just one quest credit.
        for _ in 0..2 {
            crate::gameplay_transport::kill_reward::record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session: admitted.game_session_id,
                    actor,
                },
                now,
                Some(observed),
            );
        }
    }
    assert!(queue.has_session(admitted.game_session_id));
    Ok(())
}

async fn defeat_boss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    id: u8,
    command: &mut u64,
    verify: bool,
) -> TestResult {
    let boss = quest::boss(id).ok_or("boss")?;
    if verify {
        assert_eq!(value(owner, authority, boss.storage).await?, 1);
    }
    teleport(
        owner,
        admitted,
        MovementLocalPosition {
            x: i32::from(boss.portal.x) - 1,
            y: i32::from(boss.portal.y),
            floor: i16::from(boss.portal.z),
        },
    )
    .await?;
    *command += 1;
    super::super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        *command,
        1,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    if verify {
        assert_eq!(value(owner, authority, boss.storage).await?, 2);
    }
    let target = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| {
                runtime
                    .companion_snapshot(entry.actor)
                    .is_ok_and(|snapshot| snapshot.state.policy.definition_key == boss.creature_key)
            })
            .ok_or("spawned native boss")?
            .actor
    };
    let snapper_xp = if verify && id == 1 {
        Some(experience(h).await?)
    } else {
        None
    };
    lethal(owner, admitted, target, &boss.creature_key, *command, 1).await?;
    if let Some(before_xp) = snapper_xp {
        assert!(experience(h).await? > before_xp);
        assert!(
            owner
                .runtime
                .lock()
                .await
                .visible_corpses()
                .into_iter()
                .any(|corpse| corpse.identity == target.corpse_identity()
                    && corpse.item.production_key == "oteryn:item.tibia.i6046")
        );
    }
    if verify {
        assert_eq!(value(owner, authority, boss.kill_storage).await?, 1);
        let visits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_grizzly_boss_entries WHERE character_id=encode($1,'hex')::uuid").bind(super::id(41).as_slice()).fetch_one(&h.pool).await?;
        assert!(visits > 0);
    }
    // Finish this boss's decay separately from later accelerated hunts. Its
    // authored deadline can arrive during a long run of the campaign.
    let corpse = owner
        .runtime
        .lock()
        .await
        .bound_corpse(target.corpse_identity());
    if let Some(corpse) = corpse {
        super::super::corpse_decay_fixtures::retire_hunted_corpse(
            owner,
            h,
            corpse.item.item_instance_id,
        )
        .await?;
    }
    Ok(())
}

async fn teleport(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: MovementLocalPosition,
) -> TestResult {
    let _permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let before = runtime.read_actor_position(actor).map_err(debug)?;
    let doors = crate::map::floor::BundleDoors(map.facts.doors());
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime,
        &owner.movement_cells,
        actor,
        admitted.game_session_id,
        before,
        destination,
        false,
        &doors,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}

async fn level_130(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression")?;
    let target = binding
        .policy
        .thresholds
        .iter()
        .find(|row| row.level == 130)
        .ok_or("level 130")?
        .minimum_experience
        .get();
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let before = owner
        .root
        .read_character_progression(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("progression")?;
    let amount = target
        .checked_sub(before.total_experience.get())
        .filter(|amount| *amount > 0)
        .ok_or("level eligibility XP")?;
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(240)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(amount),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, ExperienceCommitOutcome::Committed(_)),
        "{outcome:?}"
    );
    // The helper called the durable XP owner directly. Notify the normal live
    // refresh owner, which reloads level/vocation facts before NPC admission.
    owner.states.level_refresh.mark([fence.character_id]);
    Ok(())
}

async fn campaign_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources WHERE character_id=encode($1,'hex')::uuid AND transition_key='oteryn:quest-reward/chosen/hunting-campaign'").bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}
