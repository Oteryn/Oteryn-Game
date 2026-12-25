//! Everything that the experience and the credits of an ordinary kill depend on, read once for a
//! hunting group and used for its kills of the next seconds (channel memory save design 8.2).
//!
//! A picture decides nothing alone. Whatever it does not know for sure, or whatever the kill would
//! have to write besides experience and counters, answers `None`: that kill commits first, as
//! without the list.
mod copies;

pub use copies::{CopyRead, KillCopies, KillGroup};

use super::animus_mastery;
use super::channel_batch::{ExperiencePoint, ExperienceRules};
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{CharacterProgressionError, stored_context_matches, uuid_text};
use super::db::{begin_semantic_transaction, commit_semantic_read};
use super::experience_gate::{ExperienceGate, ReadMark};
use super::hunting_xp::{self, HuntingXpModifiers};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_item_transaction::SpellItemError;
use super::task_board::{self, BountyTalismanSnapshot};
use super::{DurabilityError, DurabilityRoot, prey, world_party};
use crate::domain::CharacterId;
use crate::foundation::{PartySnapshot, WorldId};
use oteryn_gameplay_progression::daily_reward::xp_boost::{XpBoostGrant, active_xp_boost_lines};
use oteryn_gameplay_quests::quest::task_board::full::WantedKills;
use sqlx::postgres::PgRow;
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

type Read<T> = Result<T, DurabilityError>;

/// A full rest, for a Character without a build row.
const RESTED: i32 = 2_520;
/// With less hunting time than this a prey bonus ends soon. A kill takes off what was hunted since
/// the last one.
const PREY_ENDS_SOON_S: i32 = 600;

/// One active Prey slot with an experience bonus.
#[derive(Debug, Clone)]
struct PreySlot {
    creature: String,
    slot: i16,
    epoch: i64,
    grade: i16,
    percent: i16,
    /// The second slot is there only for Premium, unless it was bought.
    premium_only: bool,
    /// So little hunting time is left that one of the next kills may take the last of it.
    ends_soon: bool,
}

/// One Character as the store had it at `read_at`.
#[derive(Debug, Clone)]
pub struct KillPicture {
    read_at: Instant,
    /// The Character has a progression row of the running content.
    counts: bool,
    stamina: i32,
    daily: Vec<XpBoostGrant>,
    store: Vec<XpBoostGrant>,
    /// A kill uses up a minute of a Store boost, which only its own transaction may write.
    boost_minutes: bool,
    prey: Vec<PreySlot>,
    talisman: BountyTalismanSnapshot,
    wanted: WantedKills,
    masteries: Vec<String>,
    party: PartySnapshot,
    leader_blocked: bool,
}

impl KillPicture {
    #[must_use]
    pub const fn read_at(&self) -> Instant {
        self.read_at
    }

    #[must_use]
    pub const fn party(&self) -> &PartySnapshot {
        &self.party
    }

    fn prey_ends_soon(&self) -> bool {
        self.prey.iter().any(|slot| slot.ends_soon)
    }

    /// The leader of the party may not enter a protection zone now.
    #[must_use]
    pub const fn leader_blocked(&self) -> bool {
        self.leader_blocked
    }

    #[must_use]
    pub const fn talisman(&self) -> &BountyTalismanSnapshot {
        &self.talisman
    }

    /// Whether the task board counts a kill of `race`.
    #[must_use]
    pub fn wants(&self, race: &str) -> bool {
        self.wanted.contains(race)
    }

    #[must_use]
    pub fn masteries(&self) -> &[String] {
        &self.masteries
    }

    /// The bonuses of one kill of `creature`. `None`: this kill commits first.
    #[must_use]
    pub fn modifiers(
        &self,
        creature: &str,
        premium: bool,
        live_stamina: Option<u16>,
        level: u32,
    ) -> Option<HuntingXpModifiers> {
        // The last kill of a bounty may pay dust.
        if !self.counts || self.boost_minutes || self.talisman.completion_dust(creature) > 0 {
            return None;
        }
        let since = i64::try_from(self.read_at.elapsed().as_millis()).ok()?;
        let mut slots = self
            .prey
            .iter()
            .filter(|slot| slot.creature == creature && (premium || !slot.premium_only));
        let slot = slots.next();
        if slots.next().is_some() {
            return None;
        }
        Some(HuntingXpModifiers {
            prey_slot: slot.map(|slot| slot.slot),
            prey_epoch: slot.map(|slot| slot.epoch),
            prey_grade: slot.map(|slot| slot.grade),
            prey_percent: slot.map_or(0, |slot| slot.percent),
            xp_boost_percent: active_xp_boost_lines(&self.daily, &self.store, since).percent(),
            stamina_minutes: self.stamina.min(live_stamina.map_or(i32::MAX, i32::from)),
            level,
        })
    }
}

/// What the World adds to kills, as the store had it at `read_at`.
#[derive(Debug, Clone)]
pub struct KillWorld {
    read_at: Instant,
    /// Some event of the World gives more experience now.
    bonus: bool,
    /// The creatures whose deaths an event of the World counts.
    counted: BTreeSet<String>,
}

impl KillWorld {
    #[must_use]
    pub const fn read_at(&self) -> Instant {
        self.read_at
    }

    /// Nothing of the World has a part in this kill.
    #[must_use]
    pub fn leaves_alone(&self, creature: &str) -> bool {
        !self.bonus && !self.counted.contains(creature)
    }
}

/// Whose pictures to read.
#[derive(Debug, Clone)]
pub struct PictureQuestion {
    pub world: WorldId,
    pub wanted: Vec<CharacterId>,
    /// The Characters that play in this Channel. Who of them is in a party with one of `wanted`
    /// is read too.
    pub local: Vec<CharacterId>,
}

impl DurabilityRoot {
    /// Read the pictures of `question`, and keep the level and total of each Character in the
    /// [`ExperienceGate`] of `node` unless they moved meanwhile. One pass for all of them.
    pub async fn read_kill_pictures(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        rules: Arc<dyn ExperienceRules>,
        question: PictureQuestion,
    ) -> Result<(BTreeMap<CharacterId, KillPicture>, KillWorld), CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let gate = ExperienceGate::of(node);
        let (pictures, world, points) = self
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let read_at = Instant::now();
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let (parties, characters) = find_parties(&mut tx, &question).await?;
                    // Every writer of a level holds the root, so none is half way after this.
                    let marks = lock_roots(&mut tx, gate, &characters).await?;
                    let (pictures, points) =
                        read_characters(&mut tx, &*rules, question.world, parties, &marks, read_at)
                            .await?;
                    let world = read_world(&mut tx, question.world, read_at).await?;
                    commit_semantic_read(tx, deadline).await?;
                    let points: Vec<(ReadMark, ExperiencePoint)> = marks
                        .into_iter()
                        .filter_map(|(character, mark)| Some((mark, *points.get(&character)?)))
                        .collect();
                    Ok((pictures, world, points))
                })
            })
            .await?;
        for (mark, point) in points {
            // Not kept: somebody wrote since. A kill finds no value then and commits first.
            let _ = mark.keep(point);
        }
        Ok((pictures, world))
    }
}

fn hex(bytes: &[u8; 16]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn ids<'c>(characters: impl Iterator<Item = &'c CharacterId>) -> Vec<String> {
    characters.map(|id| hex(id.as_bytes())).collect()
}

fn character(bytes: [u8; 16]) -> Read<CharacterId> {
    CharacterId::from_bytes(bytes).map_err(|_| DurabilityError::InvalidStoredState)
}

fn row_character(row: &PgRow) -> Read<CharacterId> {
    character(uuid_text(row.try_get("character_id")?)?)
}

type Parties = BTreeMap<CharacterId, PartySnapshot>;

/// The party of everybody that is asked for, and of every local member of these parties.
async fn find_parties(
    tx: &mut Transaction<'_, Postgres>,
    question: &PictureQuestion,
) -> Read<(Parties, BTreeSet<CharacterId>)> {
    let mut parties = Parties::new();
    let mut asked: BTreeSet<CharacterId> = question.wanted.iter().copied().collect();
    while !asked.is_empty() {
        let observed = world_party::observe_world_party_batch(
            tx,
            *question.world.as_bytes(),
            asked.iter().map(|id| *id.as_bytes()).collect(),
        )
        .await
        .map_err(|error| match error {
            SpellItemError::Durability(error) => error,
            SpellItemError::Database(error) => error.into(),
            _ => DurabilityError::InvalidStoredState,
        })?;
        let mut members = BTreeSet::new();
        for party in observed {
            members.extend(party.members.iter().map(|member| member.character));
            parties.insert(character(party.character)?, party);
        }
        asked = question
            .local
            .iter()
            .filter(|id| members.contains(id.as_bytes()) && !parties.contains_key(id))
            .copied()
            .collect();
    }
    let characters = parties.keys().copied().collect();
    Ok((parties, characters))
}

async fn lock_roots(
    tx: &mut Transaction<'_, Postgres>,
    gate: ExperienceGate,
    characters: &BTreeSet<CharacterId>,
) -> Read<BTreeMap<CharacterId, ReadMark>> {
    let marks = characters
        .iter()
        .map(|id| (*id, gate.begin_read(*id)))
        .collect();
    sqlx::query(
        "SELECT character_id FROM game_character_roots \
          WHERE character_id = ANY($1::text[]::uuid[]) \
          ORDER BY game_character_roots.character_id FOR SHARE",
    )
    .bind(ids(characters.iter()))
    .execute(&mut **tx)
    .await?;
    Ok(marks)
}

type Points = BTreeMap<CharacterId, ExperiencePoint>;

async fn read_characters(
    tx: &mut Transaction<'_, Postgres>,
    rules: &dyn ExperienceRules,
    world: WorldId,
    parties: Parties,
    marks: &BTreeMap<CharacterId, ReadMark>,
    read_at: Instant,
) -> Read<(BTreeMap<CharacterId, KillPicture>, Points)> {
    let world_id = hex(world.as_bytes());
    let leaders: Vec<String> = parties
        .values()
        .filter_map(|party| party.leader.as_ref().map(hex))
        .collect();
    let blocked: Vec<String> = sqlx::query_scalar(
        "SELECT character_id::text FROM game_character_pvp_state \
          WHERE character_id = ANY($1::text[]::uuid[]) AND world_id = $2::text::uuid \
            AND pz_block_until > clock_timestamp()",
    )
    .bind(leaders)
    .bind(&world_id)
    .fetch_all(&mut **tx)
    .await?;
    let blocked: BTreeSet<[u8; 16]> = blocked
        .iter()
        .map(|id| uuid_text(id))
        .collect::<Read<_>>()?;
    let rows = sqlx::query(
        "SELECT r.character_id::text AS character_id, s.level, s.total_experience, \
                s.profile_revision, s.ruleset_revision, s.content_revision, \
                s.simulation_revision, s.evidence_revision, s.declaration_revision, \
                s.policy_revision, s.reward_revision, b.stamina_minutes, \
                EXISTS (SELECT 1 FROM game_store_hunting_xp_boosts h \
                         WHERE h.character_id = r.character_id AND h.world_id = r.world_id \
                           AND h.remaining_minutes > 0) AS boost_minutes \
           FROM game_character_roots r \
           JOIN game_character_progression_state s ON s.character_id = r.character_id \
           LEFT JOIN game_character_build_state b ON b.character_id = r.character_id \
          WHERE r.character_id = ANY($1::text[]::uuid[]) AND r.world_id = $2::text::uuid",
    )
    .bind(ids(marks.keys()))
    .bind(&world_id)
    .fetch_all(&mut **tx)
    .await?;
    let (mut states, mut points) = (BTreeMap::new(), Points::new());
    for row in &rows {
        if !stored_context_matches(
            row,
            rules.context(),
            rules.policy_revision(),
            rules.reward_revision(),
        ) {
            continue;
        }
        let character = row_character(row)?;
        let level = u32::try_from(row.try_get::<i64, _>("level")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let total = row.try_get("total_experience")?;
        points.insert(character, ExperiencePoint { level, total });
        states.insert(
            character,
            (
                row.try_get::<Option<i32>, _>("stamina_minutes")?,
                row.try_get::<bool, _>("boost_minutes")?,
            ),
        );
    }
    let mut slots = read_prey(tx, marks.keys()).await?;
    let mut pictures = BTreeMap::new();
    for (character, party) in parties {
        let id = character.as_bytes();
        let state = states.get(&character);
        let (talisman, wanted) = task_board::observe_board(tx, id, world.as_bytes()).await?;
        let (daily, store) = hunting_xp::read_boost_grants(tx, id, world.as_bytes(), false).await?;
        pictures.insert(
            character,
            KillPicture {
                read_at,
                counts: state.is_some(),
                stamina: state.and_then(|(stamina, _)| *stamina).unwrap_or(RESTED),
                daily,
                store,
                boost_minutes: state.is_none_or(|(_, minutes)| *minutes),
                prey: slots.remove(&character).unwrap_or_default(),
                talisman,
                wanted,
                masteries: animus_mastery::read_in_transaction(tx, character).await?,
                leader_blocked: party.leader.is_some_and(|leader| blocked.contains(&leader)),
                party,
            },
        );
    }
    Ok((pictures, points))
}

/// The slots that `hunting_xp` would find for any creature, with the same rule of who owns them.
async fn read_prey<'c>(
    tx: &mut Transaction<'_, Postgres>,
    characters: impl Iterator<Item = &'c CharacterId>,
) -> Read<BTreeMap<CharacterId, Vec<PreySlot>>> {
    let rows = sqlx::query(
        "SELECT o.* FROM ( \
           SELECT p.character_id::text AS character_id, p.slot, p.slot_epoch, p.grade, \
                  p.bonus_type, p.bonus_percent, p.state, p.creature_key, p.creature_list, \
                  p.option, p.free_reroll_at, p.hunting_s_left, \
                  p.slot = 1 OR EXISTS (SELECT 1 FROM game_account_prey_unlocks u \
                     WHERE u.account_id = r.account_id AND u.world_id = r.world_id \
                       AND u.unlock_kind = 'PREY_SLOT_PERMANENT' AND u.target = p.slot) AS own \
             FROM game_character_prey_slots p JOIN game_character_roots r USING (character_id) \
            WHERE p.character_id = ANY($1::text[]::uuid[]) AND p.state = 'ACTIVE' \
              AND p.bonus_type = 'XP' AND p.hunting_s_left > 0) o \
          WHERE o.own OR o.slot = 2 ORDER BY o.character_id, o.slot",
    )
    .bind(ids(characters))
    .fetch_all(&mut **tx)
    .await?;
    let mut slots: BTreeMap<CharacterId, Vec<PreySlot>> = BTreeMap::new();
    for row in &rows {
        let (slot, epoch, bonus) = prey::decode_xp_slot(row)?;
        slots
            .entry(row_character(row)?)
            .or_default()
            .push(PreySlot {
                creature: row.try_get("creature_key")?,
                slot,
                epoch,
                grade: i16::from(bonus.grade),
                percent: i16::from(bonus.percent),
                premium_only: !row.try_get::<bool, _>("own")?,
                ends_soon: row.try_get::<i32, _>("hunting_s_left")? < PREY_ENDS_SOON_S,
            });
    }
    Ok(slots)
}

/// Every bonus and count of the World that `party_kill_xp` looks at, for any creature.
async fn read_world(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    read_at: Instant,
) -> Read<KillWorld> {
    use super::world_event::{competition, rounds, timed_objects};
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let at = u64::try_from(now).map_err(|_| DurabilityError::InvalidStoredState)?;
    let lightbearer = oteryn_gameplay_quests::quest::lightbearer::EVENT;
    let bonus = super::cake_event::world_bonus_at_kill_in_transaction(tx, world, at).await?
        || super::consume_transform::carried_demand::experience_bonus(tx, world, at).await?
        || timed_objects::status(tx, world, lightbearer, Some(now))
            .await?
            .0
            == oteryn_gameplay_world_change::timed_objects::Phase::Reward
        || competition::colours_winner(tx, world, now).await?.is_some()
        || rounds::bewitched_xp_percent(tx, world, at).await? != 0;
    let world_id = hex(world.as_bytes());
    let mut counted: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT s.creature_key FROM game_world_reset_active a \
           JOIN game_world_change_states s \
             ON s.world_id = a.world_id AND s.reset_epoch = a.reset_epoch \
          WHERE a.world_id = $1::text::uuid AND s.counter < s.kill_goal",
    )
    .bind(&world_id)
    .fetch_all(&mut **tx)
    .await?;
    counted.extend(super::world_event_outcomes::counted_creatures(tx, &world_id).await?);
    Ok(KillWorld {
        read_at,
        bonus,
        counted: counted.into_iter().collect(),
    })
}
