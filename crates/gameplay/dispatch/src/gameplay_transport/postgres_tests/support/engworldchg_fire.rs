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

pub(super) async fn spell_batch_notices(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    entry: &Callback,
) -> TestResult {
    use crate::foundation::runtime_actor_spell_types::{
        OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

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
    assert!(owner.server_messages_joined(*admitted));
    let drain_notices = || {
        std::iter::from_fn(|| owner.take_server_notice(*admitted))
            .map(|notice| notice.message)
            .filter(|message| matches!(message, ServerMessage::Advance(_)))
            .collect::<Vec<_>>()
    };
    drain_notices();
    let actor = admitted.runtime_actor.ok_or("spell caster")?;
    let session = admitted.game_session_id;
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
        drain_notices(),
        vec![ServerMessage::Advance("Your questlog has been updated.".into()); 2]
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
    assert!(drain_notices().is_empty());
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, KILLS).await?,
        2
    );
    Ok(())
}
