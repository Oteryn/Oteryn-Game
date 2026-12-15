use super::fixture::{Harness, debug, id};
use super::grizzly_npc_fixtures::wire::talk_with_final_reply;
use super::m39_bone_journey_fixtures::carried;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    quest_log::QuestLogObservation,
    spell_character_facts::{CastFactsLoad, load_character_cast_facts},
};
use oteryn_gameplay_quests::quest::{
    grizzly_adams as quest,
    log::{ProjectedLine, QuestLogContent},
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const REWARD: &str = "oteryn:quest-reward/chosen/hunting-campaign";

pub(super) async fn journal_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    journal: &QuestLogContent,
    phase: i64,
) -> TestResult<ProjectedLine> {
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
    let (index, entry) = journal
        .active()
        .quests()
        .iter()
        .enumerate()
        .find(|(_, entry)| entry.key == quest::QUEST)
        .ok_or("hunting journal")?;
    assert_eq!(source.copy.track_value(quest::campaign::PHASE), Some(phase));
    let line = journal
        .line(source.copy.as_ref(), u32::try_from(index)?)
        .ok_or("listed hunting campaign")?;
    assert_eq!(line.completed, phase == 11, "campaign phase {phase}");
    if phase >= 10 {
        for boss_id in [1, 3, 19] {
            let boss = quest::boss(boss_id).ok_or("campaign boss")?;
            let track = quest::storage_track(boss.storage);
            let mission_index = u32::try_from(
                entry
                    .missions
                    .iter()
                    .position(|mission| mission.track == track)
                    .ok_or("boss journal binding")?,
            )?;
            assert!(
                line.missions
                    .iter()
                    .any(|mission| mission.index == mission_index && mission.done),
                "reported boss missing from journal: {}",
                boss.name,
            );
        }
    }
    Ok(line)
}

pub(super) async fn relog(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    npc: EntityRef,
    h: &Harness,
    journal: &QuestLogContent,
) -> TestResult {
    let completed = journal_at(owner, &old, journal, 11).await?;
    let payout @ (_, consumed_sources, mints, coins) = payout_state(h).await?;
    assert_eq!(consumed_sources, 1, "one consumed campaign source");
    assert_eq!(mints, 1, "one item mint receipt");
    assert_eq!(coins, 50, "5,000 gold in carried platinum coins");
    let old_generation = old
        .item_fence
        .ok_or("original item fence")?
        .character_lease_generation;
    let mut successor = super::serpentine_tower_journey_fixtures::reconnect(owner, old, h).await?;
    assert_ne!(successor.game_session_id, old.game_session_id);
    let item_fence = successor.item_fence.ok_or("successor item fence")?;
    assert_eq!(item_fence.character_lease_generation, old_generation + 1);
    assert!(
        owner
            .current_quest_fence(old.game_session_id)
            .await
            .map_err(debug)?
            .is_none()
    );
    assert_eq!(journal_at(owner, &successor, journal, 11).await?, completed);
    assert_eq!(payout_state(h).await?, payout);

    // Grizzly reads the admitted Character's level from the live cast state.
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(owner.root, owner.character, item_fence.character_id).await
    else {
        return Err("successor's durable cast facts unavailable".into());
    };
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.try_lock().map_err(debug)?;
        assert!(
            states
                .initialize(
                    &runtime,
                    successor.runtime_actor.ok_or("successor hunter")?,
                    successor.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some(),
        );
    }
    owner.states.chat.admit(
        successor.game_session_id,
        "Grizzly hunter",
        owner.owner_now(),
    );
    owner.states.chat.set_npc_service(successor.game_session_id);
    let command = successor.continuity.next_command_id;
    talk_with_final_reply(
        owner,
        &mut successor,
        npc,
        &[(command, "hi"), (command + 1, "campaign")],
        "You have already collected your hunting campaign reward.",
    )
    .await?;
    assert_eq!(payout_state(h).await?, payout);
    assert_eq!(journal_at(owner, &successor, journal, 11).await?, completed);
    Ok(())
}

async fn payout_state(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    let (experience, sources, mints) = sqlx::query_as(
        "SELECT p.total_experience::bigint,
                (SELECT count(*) FROM game_quest_reward_sources s WHERE s.character_id=p.character_id AND s.transition_key=$2),
                (SELECT count(*) FROM game_reward_claim_mint_receipts m WHERE m.character_id=p.character_id AND m.claim_production_key=$2)
         FROM game_character_progression_state p WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(REWARD)
    .fetch_one(&h.pool)
    .await?;
    Ok((experience, sources, mints, carried(h, 3035).await?))
}
