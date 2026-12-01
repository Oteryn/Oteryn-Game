//! Source lever admission uses the shared Character boss cooldown owner.
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::{assert_item_only_fence, assert_runtime_scope_fence};
use super::super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::super::item_transfer::CurrentCharacterItemFence;
use super::super::runtime_scope_assignment::{NodeIncarnationProof, assignment_scope_key};
use super::super::{DurabilityError, DurabilityRoot};
use super::cooldown_storage::{self, BossCooldownAdmissionData, BossCooldownChange, BossRewardKey};
use crate::foundation::GameSessionId;
use oteryn_gameplay_quests::quest::world_callbacks::court_warlock as source;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

#[derive(Clone, Copy)]
pub enum SourceBossLever {
    CourtWarlock,
    Drume,
    Cradle,
    Arbaziloth,
    FacelessBane,
    NightmareBeast,
    DreadMaiden,
    FearFeaster,
    PaleWorm,
    Unwelcome,
    Lloyd,
    Lokathmor,
    Mazzinor,
    Ghulosh,
    Gorzindel,
    Oberon,
    ScourgeOfOblivion,
    Brainstealer,
    KingZelos,
    FirstDragon,
}

#[derive(Clone)]
pub struct SourceBossReservation {
    pub id: [u8; 16],
    pub lever: SourceBossLever,
    pub initiator: GameSessionId,
    pub party: Vec<CurrentCharacterItemFence>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceBossAdmission {
    Commit,
    Reconcile,
    ResolveLostUse { published_in_owner: bool },
    BeginPublication,
    FinishPublication,
    Abandon,
}

impl SourceBossLever {
    pub fn boss_key(self) -> &'static str {
        match self {
            Self::CourtWarlock => source::BOSS,
            Self::Drume => "oteryn:boss.drume",
            Self::Cradle => oteryn_gameplay_quests::quest::world_callbacks::cradle::BOSS,
            Self::Arbaziloth => "oteryn:boss.arbaziloth",
            Self::FacelessBane => "oteryn:boss.faceless_bane",
            Self::NightmareBeast => "oteryn:boss.the_nightmare_beast",
            Self::DreadMaiden => "oteryn:boss.the_dread_maiden",
            Self::FearFeaster => "oteryn:boss.the_fear_feaster",
            Self::PaleWorm => "oteryn:boss.the_pale_worm",
            Self::Unwelcome => "oteryn:boss.the_unwelcome",
            Self::Lloyd => "oteryn:boss.lloyd",
            Self::Lokathmor => "oteryn:boss.lokathmor",
            Self::Mazzinor => "oteryn:boss.mazzinor",
            Self::Ghulosh => "oteryn:boss.ghulosh",
            Self::Gorzindel => "oteryn:boss.gorzindel",
            Self::Oberon => "oteryn:boss.grand_master_oberon",
            Self::ScourgeOfOblivion => "oteryn:boss.the_scourge_of_oblivion",
            Self::Brainstealer => "oteryn:boss.the_brainstealer",
            Self::KingZelos => "oteryn:boss.king_zelos",
            Self::FirstDragon => "oteryn:boss.the_first_dragon",
        }
    }

    fn allows_successor_compensation(self) -> bool {
        !matches!(self, Self::CourtWarlock | Self::Arbaziloth)
    }

    fn maximum_party(self) -> usize {
        match self {
            Self::NightmareBeast | Self::PaleWorm | Self::ScourgeOfOblivion | Self::KingZelos => 10,
            Self::FirstDragon => 15,
            _ => 5,
        }
    }

    // The source levers use Crystal's 20-hour default or an explicit 20-hour cooldown.
    fn cooldown_seconds(self) -> u64 {
        72_000
    }

    fn party_receipt(self, keys: &[BossRewardKey]) -> Vec<u8> {
        let raw: Vec<_> = keys
            .iter()
            .flat_map(|key| key.character.as_bytes().iter().copied())
            .collect();
        if matches!(self, Self::PaleWorm) {
            // The existing receipt column is bounded to five UUIDs. Pale Worm
            // binds the whole ordered roster with a fixed-width witness. Each
            // Character still receives a cooldown row in the same transaction.
            Sha256::new()
                .chain_update(b"oteryn:pale-worm-roster:v1")
                .chain_update(raw)
                .finalize()
                .to_vec()
        } else {
            raw
        }
    }
}

impl DurabilityRoot {
    /// Charge the exact staging party and record the paid admission atomically.
    /// The live owner can reconcile an ambiguous commit before publishing its staged room.
    /// The paid admission survives owner loss (BOSS-RAID-0 §6.4).
    pub async fn source_boss_lever_admission(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reservation: SourceBossReservation,
        reset_epoch: u64,
        operation: SourceBossAdmission,
    ) -> Result<bool, DurabilityError> {
        let SourceBossReservation {
            id: admission,
            lever,
            initiator,
            mut party,
        } = reservation;
        if !(1..=lever.maximum_party()).contains(&party.len())
            || !cooldown_storage::reward_uuid(&admission)
            || !party
                .iter()
                .any(|member| member.game_session_id == initiator)
        {
            return Ok(false);
        }
        party.sort_by_key(|fence| *fence.character_id.as_bytes());
        let scope = party[0].runtime_scope;
        let generation = party[0].scope_ownership_generation;
        if party
            .windows(2)
            .any(|pair| pair[0].character_id == pair[1].character_id)
            || party.iter().any(|fence| {
                fence.runtime_scope != scope || fence.scope_ownership_generation != generation
            })
        {
            return Ok(false);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        #[cfg(any(test, feature = "test-support"))]
        let test_clock = self.quest_test_clock_handle();
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let recovering_lost = matches!(operation, SourceBossAdmission::ResolveLostUse { .. });
            if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                return if recovering_lost { Err(DurabilityError::Unavailable) } else { Ok(false) };
            }
            if !recovering_lost {
                for fence in &party {
                    if assert_item_only_fence(&mut tx, fence, &node).await?.is_err() {
                        return Ok(false);
                    }
                }
            }
            let keys = party.iter().map(|fence| {
                BossRewardKey::new(fence.character_id, lever.boss_key())
                    .map_err(|_| DurabilityError::InvalidStoredState)
            }).collect::<Result<Vec<_>, _>>()?;
            let party_bytes = lever.party_receipt(&keys);
            let scope_key = assignment_scope_key(scope);
            let existing: Option<(bool, String)> = sqlx::query_as(
                "SELECT scope_key=$2 AND scope_generation=$3::text::numeric AND boss_key=$4 AND party=$5,
                        publication_state
                   FROM game_source_boss_admissions WHERE admission=encode($1,'hex')::uuid",
            )
            .bind(admission.as_slice()).bind(scope_key.as_slice()).bind(generation.get().to_string())
            .bind(lever.boss_key()).bind(&party_bytes).fetch_optional(&mut *tx).await?;
            if operation != SourceBossAdmission::Commit {
                let Some((true, state)) = existing else {
                    return Ok(false);
                };
                if recovering_lost {
                    match state.as_str() {
                        "published" => return Ok(true),
                        "abandoned" => return Ok(false),
                        _ => {}
                    }
                }
                if !exact_cooldowns(&mut tx, &keys, &admission).await? {
                    return Ok(false);
                }
                let next = match (operation, state.as_str()) {
                    (SourceBossAdmission::Reconcile, "pending" | "publishing") => return Ok(true),
                    (SourceBossAdmission::BeginPublication, "pending" | "publishing") => "publishing",
                    (SourceBossAdmission::FinishPublication, "publishing" | "published") => "published",
                    (SourceBossAdmission::ResolveLostUse { published_in_owner: true }, "publishing") => "published",
                    (SourceBossAdmission::ResolveLostUse { published_in_owner: false }, "pending" | "publishing")
                    | (SourceBossAdmission::Abandon, "pending" | "publishing") => "abandoned",
                    _ => return Ok(false),
                };
                let transitioned = sqlx::query(
                    "UPDATE game_source_boss_admissions SET publication_state=$2
                      WHERE admission=encode($1,'hex')::uuid AND publication_state=$3",
                ).bind(admission.as_slice()).bind(next).bind(&state).execute(&mut *tx).await?;
                if transitioned.rows_affected() != 1 {
                    return Ok(false);
                }
                if next == "abandoned" {
                    cooldown_storage::compensate_boss_cooldowns_data(&mut tx, &keys, admission)
                        .await.map_err(|_| DurabilityError::InvalidStoredState)?;
                }
                commit_semantic_transaction(tx, deadline).await?;
                return Ok(!recovering_lost || next == "published");
            }
            if let Some((matches, state)) = existing {
                if matches && state == "pending" {
                    return exact_cooldowns(&mut tx, &keys, &admission).await;
                }
                return Ok(false);
            }

            let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut *tx).await?;
            let dragon_time = if matches!(lever, SourceBossLever::FirstDragon) {
                let at = now;
                #[cfg(any(test, feature = "test-support"))]
                let at = test_clock.as_ref()
                    .and_then(|clock| clock.load(std::sync::atomic::Ordering::Acquire).checked_mul(1000))
                    .filter(|&at| at >= 0)
                    .unwrap_or(at);
                let date = super::super::world_event::changes::utc_month_day(at);
                if !( (1, 14)..=(2, 12) ).contains(&date) {
                    return Ok(false);
                }
                Some(at)
            } else {
                None
            };
            for fence in &party {
                let quest_gate = match lever {
                    SourceBossLever::CourtWarlock => Some((source::QUEST, source::TRACK, 11)),
                    SourceBossLever::Drume => {
                        use oteryn_gameplay_quests::quest::hero_of_bounac as lion;
                        Some((lion::QUEST, lion::MISSION, 4))
                    }
                    _ => None,
                };
                if let Some((quest, track, minimum)) = quest_gate {
                    let stage: Option<i64> = sqlx::query_scalar(
                        "SELECT value FROM game_character_quest_tracks
                          WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3",
                    ).bind(fence.character_id.as_bytes().as_slice()).bind(quest)
                        .bind(track).fetch_optional(&mut *tx).await?;
                    if stage.is_none_or(|stage| stage < minimum) {
                        return Ok(false);
                    }
                }
                let pending: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns
                                    WHERE character_id=encode($1,'hex')::uuid)",
                ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                if pending {
                    return Ok(false);
                }
                if let Some(at) = dragon_time
                    && !first_dragon_admits(&mut tx, fence, at, initiator).await?
                {
                    return Ok(false);
                }
            }
            cooldown_storage::lock_reward_roots(&mut tx, &keys).await
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if lever.allows_successor_compensation() {
                for key in &keys {
                    // A successor can prove a pending predecessor never obtained
                    // permission to expose the encounter to its participants.
                    sqlx::query(
                        "DELETE FROM game_character_boss_cooldowns c USING game_source_boss_admissions a
                         WHERE c.character_id=encode($1,'hex')::uuid AND c.boss_key=$2
                           AND a.admission=c.admission AND a.boss_key=c.boss_key
                           AND a.scope_key=$3 AND a.scope_generation<$4::text::numeric
                           AND a.publication_state='pending'",
                    ).bind(key.character.as_bytes().as_slice()).bind(lever.boss_key())
                     .bind(scope_key.as_slice()).bind(generation.get().to_string())
                     .execute(&mut *tx).await?;
                }
            }
            let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut *tx).await?;
            let change = cooldown_storage::set_boss_cooldowns_data(&mut tx, &keys, &BossCooldownAdmissionData {
                admission, now, reset_epoch, cooldown_s: lever.cooldown_seconds(), boosted: false,
            }).await.map_err(|_| DurabilityError::InvalidStoredState)?;
            // A pre-migration decision has no new publication authority.
            if change != BossCooldownChange::Applied {
                return Ok(false);
            }
            let inserted = sqlx::query(
                "INSERT INTO game_source_boss_admissions(admission,scope_key,scope_generation,boss_key,party,publication_state)
                 VALUES(encode($1,'hex')::uuid,$2,$3::text::numeric,$4,$5,'pending')
                 ON CONFLICT (admission) DO NOTHING",
            ).bind(admission.as_slice()).bind(scope_key.as_slice()).bind(generation.get().to_string())
                .bind(lever.boss_key()).bind(party_bytes)
                .execute(&mut *tx).await?;
            if inserted.rows_affected() != 1 {
                return Ok(false);
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(true)
        })).await
    }
}

async fn first_dragon_admits(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    now: i64,
    initiator: GameSessionId,
) -> Result<bool, DurabilityError> {
    // Published characters may still carry the former activator-only cooldown.
    let allowed = sqlx::query_scalar(
        "SELECT (NOT $3 OR EXISTS (
            SELECT 1 FROM game_character_quest_tracks
            WHERE character_id=encode($1,'hex')::uuid
              AND track_key='oteryn:quest-progress/quest/u11_02/the_first_dragon/questline'
              AND value=1
         )) AND NOT EXISTS (
            SELECT 1 FROM game_character_quest_tracks
            WHERE character_id=encode($1,'hex')::uuid
              AND track_key='oteryn:quest-progress/quest/u11_02/the_first_dragon/source_finale_entered_at'
              AND value > $2
         )",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(now / 1000 - 72_000)
    .bind(fence.game_session_id == initiator)
    .fetch_one(&mut **tx)
    .await?;
    Ok(allowed)
}

async fn exact_cooldowns(
    tx: &mut Transaction<'_, Postgres>,
    keys: &[BossRewardKey],
    admission: &[u8; 16],
) -> Result<bool, DurabilityError> {
    cooldown_storage::lock_reward_roots(tx, keys)
        .await
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    for key in keys {
        if !cooldown_storage::read_boss_cooldown_data(tx, key)
            .await
            .map_err(|_| DurabilityError::InvalidStoredState)?
            .is_some_and(|state| &state.admission == admission)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
#[test]
fn q115_feaster_pale_worm_receipt_binds_the_whole_ten_player_roster()
-> Result<(), Box<dyn std::error::Error>> {
    let keys = (1..=10)
        .map(|tag| {
            let mut bytes = [tag; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            let player = crate::domain::CharacterId::from_bytes(bytes)
                .map_err(|error| format!("{error:?}"))?;
            Ok::<_, Box<dyn std::error::Error>>(BossRewardKey::new(
                player,
                SourceBossLever::PaleWorm.boss_key(),
            )?)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let source = SourceBossLever::PaleWorm;
    assert_eq!(source.maximum_party(), keys.len());
    assert_eq!(source.party_receipt(&keys).len(), 32);
    assert_ne!(
        source.party_receipt(&keys),
        source.party_receipt(&keys[..9])
    );
    assert_eq!(
        SourceBossLever::Unwelcome.party_receipt(&keys[..5]).len(),
        80
    );
    Ok(())
}
