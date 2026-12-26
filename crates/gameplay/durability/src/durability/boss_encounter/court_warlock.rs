//! Source lever admission uses the shared Character boss cooldown owner.
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::{assert_item_only_fence, assert_runtime_scope_fence};
use super::super::db::{
    begin_semantic_transaction, bound_periodic_lock_wait, commit_semantic_transaction,
    try_lock_admission_relations,
};
use super::super::item_transfer::CurrentCharacterItemFence;
use super::super::runtime_scope_assignment::{NodeIncarnationProof, assignment_scope_key};
use super::super::{DurabilityError, DurabilityRoot};
use super::cooldown_storage::{
    self, BossCooldownAdmissionData, BossCooldownChange, BossRewardKey, BossRewardStateError,
};
use oteryn_gameplay_quests::quest::world_callbacks::court_warlock as source;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use std::{future::Future, pin::Pin};

pub type SourceBossCommit<'a> =
    Pin<Box<dyn Future<Output = Result<(), DurabilityError>> + Send + 'a>>;

/// A lever whose boss, price and gate come from its content row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRoom {
    pub boss: &'static str,
    pub creature: &'static str,
    /// 0 checks an open cooldown but starts none.
    pub cooldown_s: u32,
    /// The new cooldown takes the place of an open one, which then refuses nothing.
    pub replaces: bool,
    /// The cooldown is for a boss that died. It binds a player who died in the same fight too.
    pub at_kill: bool,
    pub max_party: u8,
    /// Quest, track and the lowest stage that every member needs.
    pub gate: Option<(&'static str, &'static str, i64)>,
}

#[derive(Clone, Copy)]
pub enum SourceBossLever {
    CourtWarlock,
    Cradle,
    Drume,
    Arbaziloth,
    FacelessBane,
    NightmareBeast,
    DreadMaiden,
    FearFeaster,
    PaleWorm,
    Unwelcome,
    DukeKrule,
    EarlOsam,
    LordAzaram,
    ScarlettEtzel,
    Room(SourceRoom),
}

#[derive(Clone)]
pub struct SourceBossReservation {
    pub id: [u8; 16],
    pub lever: SourceBossLever,
    pub party: Vec<CurrentCharacterItemFence>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceBossAdmission {
    Commit,
    Reconcile,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    creature_key: String,
    cooldown_seconds: u32,
    max_party: u8,
}

struct Lever {
    boss: String,
    admission: Admission,
}

impl Admission {
    fn resolve(self) -> Option<Lever> {
        let suffix = self.creature_key.strip_prefix("oteryn:creature.")?;
        if suffix.is_empty() || self.max_party == 0 || self.cooldown_seconds == 0 {
            return None;
        }
        Some(Lever {
            boss: format!("oteryn:boss.{suffix}"),
            admission: self,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Levers<C, A> {
    court_warlock: A,
    cradle: A,
    drume: A,
    arbaziloth: C,
    faceless_bane: C,
    nightmare_beast: C,
    dread_maiden: C,
    fear_feaster: C,
    pale_worm: C,
    unwelcome: C,
    duke_krule: C,
    earl_osam: C,
    lord_azaram: C,
    scarlett_etzel: C,
    court_warlock_stage: i64,
    drume_stage: i64,
}

fn load_levers() -> Option<Levers<Lever, Lever>> {
    let paths: Levers<String, Admission> = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/source-levers.json"
    ))
    .ok()?;
    let rows =
        oteryn_gameplay_content::content::bosses::activity_template::captured_boss_levers().ok()?;
    let capture = |path: String| {
        let row = rows.iter().find(|row| row.path == path)?;
        Admission {
            creature_key: row.creature_key.clone()?,
            cooldown_seconds: row.cooldown_seconds?,
            max_party: row.lever_positions.len().try_into().ok()?,
        }
        .resolve()
    };
    Some(Levers {
        court_warlock: paths.court_warlock.resolve()?,
        cradle: paths.cradle.resolve()?,
        drume: paths.drume.resolve()?,
        arbaziloth: capture(paths.arbaziloth)?,
        faceless_bane: capture(paths.faceless_bane)?,
        nightmare_beast: capture(paths.nightmare_beast)?,
        dread_maiden: capture(paths.dread_maiden)?,
        fear_feaster: capture(paths.fear_feaster)?,
        pale_worm: capture(paths.pale_worm)?,
        unwelcome: capture(paths.unwelcome)?,
        duke_krule: capture(paths.duke_krule)?,
        earl_osam: capture(paths.earl_osam)?,
        lord_azaram: capture(paths.lord_azaram)?,
        scarlett_etzel: capture(paths.scarlett_etzel)?,
        court_warlock_stage: paths.court_warlock_stage,
        drume_stage: paths.drume_stage,
    })
}

// Every named lever must resolve before the first admission transaction.
#[allow(clippy::expect_used)]
static LEVERS: std::sync::LazyLock<Levers<Lever, Lever>> =
    std::sync::LazyLock::new(|| load_levers().expect("invalid source lever catalogue"));

#[test]
fn source_levers_load() {
    assert!(load_levers().is_some());
}

impl SourceBossLever {
    fn admission(self) -> (&'static str, &'static str, u32, u8) {
        let lever = match self {
            Self::CourtWarlock => &LEVERS.court_warlock,
            Self::Cradle => &LEVERS.cradle,
            Self::Drume => &LEVERS.drume,
            Self::Arbaziloth => &LEVERS.arbaziloth,
            Self::FacelessBane => &LEVERS.faceless_bane,
            Self::NightmareBeast => &LEVERS.nightmare_beast,
            Self::DreadMaiden => &LEVERS.dread_maiden,
            Self::FearFeaster => &LEVERS.fear_feaster,
            Self::PaleWorm => &LEVERS.pale_worm,
            Self::Unwelcome => &LEVERS.unwelcome,
            Self::DukeKrule => &LEVERS.duke_krule,
            Self::EarlOsam => &LEVERS.earl_osam,
            Self::LordAzaram => &LEVERS.lord_azaram,
            Self::ScarlettEtzel => &LEVERS.scarlett_etzel,
            Self::Room(room) => return (room.boss, room.creature, room.cooldown_s, room.max_party),
        };
        let row = &lever.admission;
        (
            &lever.boss,
            &row.creature_key,
            row.cooldown_seconds,
            row.max_party,
        )
    }

    pub fn boss(self) -> &'static str {
        self.admission().0
    }

    pub fn boss_key(self) -> &'static str {
        self.boss()
    }

    /// The creature that `BossLever` names to the players.
    pub fn creature(self) -> &'static str {
        self.admission().1
    }

    fn cooldown_seconds(self) -> u64 {
        u64::from(self.admission().2)
    }

    fn max_party(self) -> usize {
        usize::from(self.admission().3)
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
        } else if matches!(self, Self::Room(_)) && keys.len() > 5 {
            Sha256::new()
                .chain_update(b"oteryn:boss-room-roster:v1")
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
        self.source_boss_lever_admission_with(
            authority,
            node,
            reservation,
            reset_epoch,
            operation,
            &(),
            |(), commit| commit,
        )
        .await
        .map(|result| result.is_some())
    }

    /// Let the live owner revalidate and stage its encounter after the fenced
    /// SQL checks, while the charge can still be rolled back.
    #[allow(
        clippy::too_many_arguments,
        reason = "durable admission fences and the live publication step are independently supplied"
    )]
    pub async fn source_boss_lever_admission_with<C: Sync, T: Send>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reservation: SourceBossReservation,
        reset_epoch: u64,
        operation: SourceBossAdmission,
        context: &C,
        publish: impl for<'a> FnOnce(
            &'a C,
            SourceBossCommit<'a>,
        ) -> Pin<
            Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>,
        > + Send,
    ) -> Result<Option<T>, DurabilityError> {
        let SourceBossReservation {
            id: admission,
            lever,
            mut party,
        } = reservation;
        if !(1..=lever.max_party()).contains(&party.len())
            || !cooldown_storage::reward_uuid(&admission)
        {
            return Ok(None);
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
            return Ok(None);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = context;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            bound_periodic_lock_wait(&mut tx).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let world = scope.world_id();
            let epoch = reset_epoch.to_string();
            // A daily draw can lock the reset pointer from another Channel.
            // Keep the shared holder and admission locks available between retries.
            let current: Option<bool> = if operation == SourceBossAdmission::Commit {
                let current = sqlx::query_scalar(
                    "SELECT reset_epoch=$2::text::numeric FROM game_world_reset_read_locked(encode($1,'hex')::uuid)",
                ).bind(world.as_bytes().as_slice()).bind(&epoch).fetch_optional(&mut *tx).await?;
                if current == Some(false) {
                    return Ok(None);
                }
                current
            } else {
                None
            };
            try_lock_admission_relations(&mut tx).await?;
            if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                return Ok(None);
            }
            for fence in &party {
                if assert_item_only_fence(&mut tx, fence, &node).await?.is_err() {
                    // A stale party cannot establish that its previous payment is absent.
                    return if operation == SourceBossAdmission::Reconcile {
                        Err(DurabilityError::CommitRejected)
                    } else {
                        Ok(None)
                    };
                }
            }
            let keys = party.iter().map(|fence| {
                BossRewardKey::new(fence.character_id, lever.boss_key())
                    .map_err(|_| DurabilityError::InvalidStoredState)
            }).collect::<Result<Vec<_>, _>>()?;
            let party_bytes = lever.party_receipt(&keys);
            let scope_key = assignment_scope_key(scope);
            let exact: Option<bool> = sqlx::query_scalar(
                "SELECT scope_key=$2 AND scope_generation=$3::text::numeric AND boss_key=$4 AND party=$5
                   FROM game_source_boss_admissions WHERE admission=encode($1,'hex')::uuid",
            )
            .bind(admission.as_slice()).bind(scope_key.as_slice()).bind(generation.get().to_string())
            .bind(lever.boss_key()).bind(&party_bytes).fetch_optional(&mut *tx).await?;
            if operation == SourceBossAdmission::Reconcile {
                if exact != Some(true) || !exact_cooldowns(&mut tx, &keys, &admission).await? {
                    return Ok(None);
                }
                return publish(context, Box::pin(super::super::db::commit_semantic_read(tx, deadline))).await.map(Some);
            }
            if exact.is_some() {
                return Ok(None);
            }

            for fence in &party {
                let quest_gate = match lever {
                    SourceBossLever::CourtWarlock => Some((source::QUEST, source::TRACK, LEVERS.court_warlock_stage)),
                    SourceBossLever::Drume => {
                        use oteryn_gameplay_quests::quest::hero_of_bounac as lion;
                        Some((lion::QUEST, lion::MISSION, LEVERS.drume_stage))
                    }
                    SourceBossLever::Arbaziloth
                    | SourceBossLever::FacelessBane
                    | SourceBossLever::NightmareBeast
                    | SourceBossLever::DreadMaiden
                    | SourceBossLever::FearFeaster
                    | SourceBossLever::PaleWorm
                    | SourceBossLever::Cradle
                    | SourceBossLever::Unwelcome
                    | SourceBossLever::DukeKrule
                    | SourceBossLever::EarlOsam
                    | SourceBossLever::LordAzaram
                    | SourceBossLever::ScarlettEtzel => None,
                    SourceBossLever::Room(room) => room.gate,
                };
                if let Some((quest, track, minimum)) = quest_gate {
                    let stage: Option<i64> = sqlx::query_scalar(
                        "SELECT value FROM game_character_quest_tracks
                          WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3",
                    ).bind(fence.character_id.as_bytes().as_slice()).bind(quest)
                        .bind(track).fetch_optional(&mut *tx).await?;
                    if stage.is_none_or(|stage| stage < minimum) {
                        return Ok(None);
                    }
                }
                let pending: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns
                                    WHERE character_id=encode($1,'hex')::uuid)",
                ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                if pending && !matches!(lever, SourceBossLever::Room(room) if room.at_kill) {
                    return Ok(None);
                }
            }
            cooldown_storage::lock_reward_roots(&mut tx, &keys).await
                .map_err(cooldown_error)?;
            // Read the selection after acquiring the reset lock, which also serializes the first draw.
            let boosted_epoch = if current == Some(true) {
                crate::durability::activity_handoff::boss_room::cooldown::latest_boss_boost_epoch(
                    &mut tx, world, lever.creature(),
                ).await?.as_deref().map(str::parse).transpose()
                    .map_err(|_| DurabilityError::InvalidStoredState)?
            } else {
                None
            };
            let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut *tx).await?;
            if matches!(lever, SourceBossLever::Room(room) if room.replaces) {
                // The same transaction writes the new row, under the root locks above.
                for key in &keys {
                    sqlx::query(
                        "DELETE FROM game_character_boss_cooldowns
                          WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2",
                    ).bind(key.character.as_bytes().as_slice()).bind(key.boss.as_str())
                        .execute(&mut *tx).await?;
                }
            }
            let change = cooldown_storage::set_boss_cooldowns_data(&mut tx, &keys, &BossCooldownAdmissionData {
                admission, now, reset_epoch, cooldown_s: lever.cooldown_seconds(), boosted_epoch,
            }).await.map_err(cooldown_error)?;
            // A pre-migration decision has no new publication authority.
            if change != BossCooldownChange::Applied {
                return Ok(None);
            }
            let inserted = sqlx::query(
                "INSERT INTO game_source_boss_admissions(admission,scope_key,scope_generation,boss_key,party)
                 VALUES(encode($1,'hex')::uuid,$2,$3::text::numeric,$4,$5)
                 ON CONFLICT (admission) DO NOTHING",
            ).bind(admission.as_slice()).bind(scope_key.as_slice()).bind(generation.get().to_string())
                .bind(lever.boss_key()).bind(party_bytes).execute(&mut *tx).await?;
            if inserted.rows_affected() != 1 {
                return Ok(None);
            }
            // The write is staged. COMMIT still has the semantic pass deadline
            // and must keep its normal acknowledgement/reconciliation behavior.
            sqlx::query("SET LOCAL lock_timeout = '0'").execute(&mut *tx).await?;
            publish(context, Box::pin(commit_semantic_transaction(tx, deadline))).await.map(Some)
        })).await
    }
}

pub(super) fn cooldown_error(error: BossRewardStateError) -> DurabilityError {
    match error {
        BossRewardStateError::Unavailable(error) => error,
        _ => DurabilityError::InvalidStoredState,
    }
}

async fn exact_cooldowns(
    tx: &mut Transaction<'_, Postgres>,
    keys: &[BossRewardKey],
    admission: &[u8; 16],
) -> Result<bool, DurabilityError> {
    cooldown_storage::lock_reward_roots(tx, keys)
        .await
        .map_err(cooldown_error)?;
    for key in keys {
        if !cooldown_storage::read_boss_cooldown_data(tx, key)
            .await
            .map_err(cooldown_error)?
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
                SourceBossLever::PaleWorm.boss(),
            )?)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let source = SourceBossLever::PaleWorm;
    assert_eq!(source.max_party(), keys.len());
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
