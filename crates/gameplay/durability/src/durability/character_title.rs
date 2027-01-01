//! CHARINFO durable title facts. Writes are fenced by the existing reconciled
//! Character authority and never copy the native facts used for qualification.

use super::DurabilityRoot;
use super::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority, assert_recovery_fence,
};
use super::character_cyclopedia::DiscoveryRoster;
use super::db::{begin_semantic_transaction, commit_semantic_transaction};
use super::highscore_snapshot::BOSS_POINTS_CATEGORY;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::CharacterId;
use oteryn_protocol_oteryn::character_info::{
    CharacterTitle, TRACKED_CREATURES, TitleFacts, TitleLifetime, newly_eligible,
    qualified_selection, qualify, valid_at,
};
use oteryn_protocol_oteryn::character_info::{
    HISTORY_WINDOW_MS, PVP_KILL_HISTORY_WINDOW_MS, PageRequest,
};
use sqlx::Row;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/quests/title-tracks.json"),
    weekly: Key,
    cuisine_prefix: Key,
    augustin: Key,
    opticording: Key,
    island: Key,
);

#[path = "character_title/charm.rs"]
mod charm;
#[path = "character_title/completion.rs"]
mod completion;
#[path = "character_title/cosmetics.rs"]
mod cosmetics;
#[path = "character_title/enhancements.rs"]
mod enhancements;
#[path = "character_title/exploration.rs"]
mod exploration;

#[derive(Debug)]
pub enum CharacterInfoReadError {
    AuthorizationDenied,
    Authority(CharacterAuthorityError),
}

impl From<CharacterAuthorityError> for CharacterInfoReadError {
    fn from(error: CharacterAuthorityError) -> Self {
        Self::Authority(error)
    }
}

impl From<super::DurabilityError> for CharacterInfoReadError {
    fn from(error: super::DurabilityError) -> Self {
        CharacterAuthorityError::from(error).into()
    }
}

/// The selection decision under the current character/session fence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleSelection {
    Selected(u64),
    Ineligible(CharacterTitle),
}

struct Sources {
    charm: Option<&'static charm::Source>,
    completion: Option<&'static completion::Source>,
    cosmetics: Option<cosmetics::Source>,
    enhancements: Option<&'static enhancements::Source>,
    exploration: Option<exploration::Source>,
}

impl Sources {
    fn new(cosmetics: Option<NativeCosmeticsView>, discovery: Option<DiscoveryRoster>) -> Self {
        Self {
            charm: charm::source(),
            completion: completion::source(),
            cosmetics: cosmetics.map(cosmetics::Source::new),
            enhancements: enhancements::source(),
            exploration: discovery.and_then(exploration::Source::new),
        }
    }
}

/// Automatic title and badge refresh accepts the current gameplay fence or the
/// named House's independently fenced custody of the same session.
pub(super) async fn assert_award_refresh_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
) -> Result<bool, super::DurabilityError> {
    if super::character_progression::assert_session_fence(tx, fence, node)
        .await?
        .is_ok()
    {
        return Ok(true);
    }
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    ) {
        return Ok(false);
    }
    let origin: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(origin_channel_id) FROM game_durability_reconnect_sessions \
         WHERE game_session_id=encode($1,'hex')::uuid AND runtime_scope_house_key IS NOT NULL",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .flatten();
    let Some(origin) = origin.and_then(|bytes| bytes.try_into().ok()) else {
        return Ok(false);
    };
    Ok(
        super::house_hireling::fence::assert_house_custody_fence(tx, node, fence, origin)
            .await?
            .is_some(),
    )
}

/// Only the fenced quest transaction calls this after persisting the Eternity flag.
pub(super) async fn grant_pensive_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
) -> Result<(), super::DurabilityError> {
    sqlx::query("INSERT INTO game_character_titles(character_id,title,earned_at_unix_ms) SELECT encode($1,'hex')::uuid,$2,floor(extract(epoch FROM statement_timestamp())*1000)::bigint WHERE EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$3 AND value=1) ON CONFLICT DO NOTHING")
        .bind(character.as_bytes().as_slice()).bind(i16::from(CharacterTitle::PensiveWanderer.id()))
        .bind(format!("{}eternity", oteryn_gameplay_quests::quest::monk_shrines::FLAG_PREFIX))
        .execute(&mut **tx).await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterTitleState {
    pub earned: Vec<(CharacterTitle, Option<i64>)>,
    pub selected: Option<CharacterTitle>,
    pub revision: u64,
}

fn decode_title(value: i16) -> Result<CharacterTitle, CharacterAuthorityError> {
    u8::try_from(value)
        .ok()
        .and_then(CharacterTitle::from_id)
        .ok_or(CharacterAuthorityError::Rejected)
}

/// Stored ids of the conditional titles whose predicate no longer holds. Global revokes these
/// titles (Adept Enhancer, Globetrotter) instead of keeping them earned.
fn revoked_conditional_titles(facts: TitleFacts) -> Vec<i16> {
    CharacterTitle::ALL
        .into_iter()
        .filter(|title| {
            let qualification = qualify(*title, facts);
            qualification.lifetime == TitleLifetime::Conditional && !qualification.eligible
        })
        .map(|title| i16::from(title.id()))
        .collect()
}

/// Quest exchanges run under the Character root lock and read current earned titles.
pub(super) async fn holds_required_titles(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    required: &[u8],
    cosmetics: Option<&NativeCosmeticsView>,
) -> Result<bool, super::DurabilityError> {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let ids: Vec<_> = required.iter().copied().map(i16::from).collect();
    let held = sqlx::query_scalar::<_, i16>(
        "SELECT title FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid \
            AND title=ANY($2) AND (expires_at_unix_ms IS NULL OR expires_at_unix_ms>$3)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&ids)
    .bind(now)
    .fetch_all(&mut **tx)
    .await?;
    if held.len() != required.len() {
        return Ok(false);
    }

    let mut live_facts = None;
    for id in required {
        let title =
            CharacterTitle::from_id(*id).ok_or(super::DurabilityError::InvalidStoredState)?;
        if !title.permanent() {
            if live_facts.is_none() {
                let sources = Sources::new(cosmetics.cloned(), None);
                live_facts = Some(read_title_facts(tx, character, now, &sources, false).await?);
            }
            if !live_facts.is_some_and(|facts| valid_at(qualify(title, facts), now)) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// One read of every native owner a title rule names (`TitleRule`). Absent owners count as
/// zero/false. Highscore leads come from the published World snapshot (0129), filter 0, rank 1.
async fn read_title_facts(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    now_unix_ms: i64,
    sources: &Sources,
    requalify_self: bool,
) -> Result<TitleFacts, super::DurabilityError> {
    // Bestiary/Charm writes serialize on this root through assert_gameplay_fence. Hold a
    // shared lock until the caller's grant commits, so spending cannot invalidate Beastly's
    // observed available balance between qualification and insertion.
    if requalify_self {
        sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
            .bind(character.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    }
    let row = sqlx::query(TITLE_FACTS_SQL)
        .bind(character.as_bytes().as_slice())
        .bind(TRACKED_CREATURES.as_slice())
        .bind(now_unix_ms)
        .bind(format!(
            "{}eternity",
            oteryn_gameplay_quests::quest::monk_shrines::FLAG_PREFIX
        ))
        .bind(i32::from(BOSS_POINTS_CATEGORY))
        .bind(PROFILE.weekly)
        .bind(PROFILE.cuisine_prefix)
        .bind(PROFILE.augustin)
        .bind(PROFILE.opticording)
        .bind(PROFILE.island)
        .fetch_one(&mut **tx)
        .await?;
    let count = |value: i64| u32::try_from(value.max(0)).unwrap_or(u32::MAX);
    let leads: Vec<i32> = row.try_get("world_leads")?;
    let bosses: Vec<i64> = row.try_get("bosses_unlocked")?;
    let kills: Vec<i64> = row.try_get("tracked_kills")?;
    let mut tracked_kills = [0; TRACKED_CREATURES.len()];
    for (slot, value) in tracked_kills.iter_mut().zip(kills) {
        *slot = count(value);
    }
    let mut bosses_unlocked = [0; 3];
    for (slot, value) in bosses_unlocked.iter_mut().zip(bosses) {
        *slot = count(value);
    }
    let available_charm_points = match sources.charm {
        Some(source) => source.available(tx, character).await?,
        None => 0,
    };
    let cosmetics = match &sources.cosmetics {
        Some(source) => source.read(tx, character).await?,
        None => cosmetics::Facts::default(),
    };
    let completion = match sources.completion {
        Some(source) => source.read(tx, character).await?,
        None => completion::Facts::default(),
    };
    let enhancements = match sources.enhancements {
        Some(source) => source.read(tx, character).await?,
        None => enhancements::Facts::default(),
    };
    let explored_map_percent = match &sources.exploration {
        Some(source) => source.read(tx, character).await?,
        None => 0,
    };
    let rotation = now_unix_ms / 1000 / i64::from(super::tibiadrome::ROTATION_SECONDS);
    if requalify_self {
        super::tibiadrome::publish(
            tx,
            character,
            u32::try_from(rotation).map_err(|_| super::DurabilityError::InvalidStoredState)?,
        )
        .await?;
    }
    let drome_champion: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_tibiadrome_awards WHERE character_id=encode($1,'hex')::uuid AND rotation=$2 AND rank<=5)")
        .bind(character.as_bytes().as_slice()).bind(rotation-1).fetch_one(&mut **tx).await?;
    Ok(TitleFacts {
        task_board_points: u64::try_from(row.try_get::<i64, _>("task_board_points")?.max(0))
            .unwrap_or(u64::MAX),
        hot_cuisine_menu: row.try_get("hot_cuisine_menu")?,
        hero_of_bounac_finale: row.try_get("hero_of_bounac_finale")?,
        planegazer_finale: row.try_get("planegazer_finale")?,
        rotten_blood_completed: row.try_get("rotten_blood_completed")?,
        schrodinger_visit: row.try_get("schrodinger_visit")?,
        formal_dress_quest: cosmetics.formal_dress_quest,
        explored_map_percent,
        drome_rota_top_five: drome_champion,
        next_rotation_unix_ms: drome_champion
            .then_some((rotation + 1) * i64::from(super::tibiadrome::ROTATION_SECONDS) * 1000),
        monk_pilgrimage: row.try_get("monk_pilgrimage")?,
        weapon_mastery: enhancements.weapon_mastery,
        all_grade_three_mods: enhancements.all_grade_three_mods,
        all_map_areas_discovered: if sources.exploration.is_some() {
            explored_map_percent == 100
        } else {
            row.try_get("map_discovered")?
        },
        bank_balance: row.try_get("bank_balance")?,
        level: count(row.try_get("level")?),
        world_leads: leads
            .into_iter()
            .filter(|category| (0..16).contains(category))
            .fold(0, |bits, category| bits | (1 << category)),
        login_streak: count(row.try_get::<i32, _>("login_streak")?.into()),
        guild_leader: row.try_get("guild_leader")?,
        boss_points: row.try_get("boss_points")?,
        bosses_unlocked,
        tracked_kills,
        character_decade: row.try_get("character_decade")?,
        available_charm_points,
        mounts_unlocked: cosmetics.mounts,
        full_outfits: cosmetics.full_outfits,
        outfits_unlocked: cosmetics.outfits,
        bestiary_classes_complete: completion.bestiary_classes,
        all_bestiary_complete: completion.all_bestiary,
        boss_categories_complete: completion.boss_categories,
        all_bosses_complete: completion.all_bosses,
    })
}

// Collapse immutable kill history once per read. A correlated LIMIT 1 per boss/category
// rescanned receipts without a (Character, boss) index and exhausted the semantic pass.
// Crystal player_title.cpp:213 requires more than 10 points for Big Boss. Use the
// committed score from the same snapshot row that establishes first place.
const TITLE_FACTS_SQL: &str = "WITH me AS (SELECT character_id,account_id,world_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid), \
 boss_categories AS MATERIALIZED (SELECT DISTINCT ON (boss_key) boss_key,category FROM game_character_bosstiary_kill_receipts WHERE character_id=encode($1,'hex')::uuid) SELECT \
 COALESCE((SELECT value FROM game_character_quest_tracks q WHERE q.character_id=me.character_id AND q.track_key=$6),0)::bigint AS task_board_points, \
 (SELECT count(*)=15 FROM game_character_quest_tracks q WHERE q.character_id=me.character_id AND q.track_key=ANY(ARRAY(SELECT $7::text||n::text FROM generate_series(2,16) n)) AND q.value>=1) AS hot_cuisine_menu, \
 EXISTS(SELECT 1 FROM game_character_quest_tracks q WHERE q.character_id=me.character_id AND q.track_key=$8 AND q.value=1) AS hero_of_bounac_finale, \
 EXISTS(SELECT 1 FROM game_character_quest_states q WHERE q.character_id=me.character_id AND q.quest_key=$9 AND q.completed_character_revision IS NOT NULL) AS planegazer_finale, \
 EXISTS(SELECT 1 FROM game_character_rotten_blood r WHERE r.character_id=me.character_id AND r.completed) AS rotten_blood_completed, \
 EXISTS(SELECT 1 FROM game_character_quest_tracks q WHERE q.character_id=me.character_id AND q.track_key=$10 AND q.value=1) AS schrodinger_visit, \
 COALESCE((SELECT (progress->>'discovered')::boolean FROM game_character_cyclopedia c WHERE c.character_id=me.character_id),false) AS map_discovered, \
 EXISTS(SELECT 1 FROM game_character_quest_tracks q WHERE q.character_id=me.character_id AND q.track_key=$4 AND q.value=1) AS monk_pilgrimage, \
 COALESCE((SELECT balance FROM game_account_bank_balances b WHERE b.account_id=me.account_id AND b.world_id=me.world_id),0)::bigint AS bank_balance, \
 COALESCE((SELECT level FROM game_character_progression_state p WHERE p.character_id=me.character_id),0)::bigint AS level, \
 ARRAY(SELECT h.category FROM game_world_highscore_heads h JOIN game_world_highscore_rows w ON w.snapshot_id=h.current_snapshot_id AND w.filter=0 AND w.position=1 WHERE h.world_id=me.world_id AND w.character_id=me.character_id AND (h.category<>$5 OR w.value_primary>10) ORDER BY h.category) AS world_leads, \
 COALESCE((SELECT max(streak) FROM game_character_daily_rewards d WHERE d.character_id=me.character_id),0)::integer AS login_streak, \
 EXISTS(SELECT 1 FROM game_guild_members g WHERE g.character_id=me.character_id AND g.rank_level=1) AS guild_leader, \
 COALESCE((SELECT sum(boss_points) FROM game_character_bosstiary_progress p WHERE p.character_id=me.character_id),0)::bigint AS boss_points, \
 ARRAY(SELECT (SELECT count(*) FROM game_character_bosstiary_progress p JOIN boss_categories k USING(boss_key) WHERE p.character_id=me.character_id AND p.boss_points>0 AND k.category=c.category) \
   FROM unnest(ARRAY['bane','archfoe','nemesis']) WITH ORDINALITY c(category,n) ORDER BY c.n) AS bosses_unlocked, \
 ARRAY(SELECT greatest(COALESCE((SELECT kill_count FROM game_character_bestiary_progress b WHERE b.character_id=me.character_id AND b.race_key=t.key),0), \
   COALESCE((SELECT kill_count FROM game_character_bosstiary_progress p WHERE p.character_id=me.character_id AND p.boss_key=t.key),0)) \
   FROM unnest($2::text[]) WITH ORDINALITY t(key,n) ORDER BY t.n) AS tracked_kills, \
 COALESCE((SELECT to_timestamp(min(occurred_at)/1000.0)+interval '10 years'<=to_timestamp($3/1000.0) FROM game_character_creation_receipts r WHERE r.character_id=me.character_id),false) AS character_decade \
 FROM me";

impl DurabilityRoot {
    /// PAR-P12a automatic unlock (Crystal `PlayerTitle::checkAndUpdateNewTitles`,
    /// `player_title.cpp:123`): in one fenced transaction, grant every newly eligible title
    /// from the native facts, clear a selection that no longer qualifies and revoke the
    /// non-permanent titles whose predicate fails. Returns the titles granted now.
    pub async fn refresh_character_titles(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        now_unix_ms: i64,
        cosmetics: Option<NativeCosmeticsView>,
        discovery: Option<DiscoveryRoster>,
    ) -> Result<Vec<CharacterTitle>, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let character = fence.character_id;
        let sources = Sources::new(cosmetics, discovery);
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            super::db::lock_admission_relations(&mut tx).await?;
            if !assert_award_refresh_fence(&mut tx, &fence, &node).await? {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let facts = read_title_facts(&mut tx, character, now_unix_ms, &sources, true).await?;
            let rows: Vec<(i16, Option<i64>)> = sqlx::query_as("SELECT title,expires_at_unix_ms FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid ORDER BY title FOR UPDATE")
                .bind(character.as_bytes().as_slice()).fetch_all(&mut *tx).await?;
            let mut earned = Vec::with_capacity(rows.len());
            let mut expired = Vec::new();
            for (raw, expiry) in rows {
                let title = match decode_title(raw) { Ok(title) => title, Err(error) => return Ok(Err(error)) };
                if expiry.is_some_and(|expiry| expiry <= now_unix_ms) {
                    expired.push(raw);
                } else {
                    earned.push(title);
                }
            }
            if !expired.is_empty() {
                // Expiration ends the old selection even when the title is earned again below.
                sqlx::query("UPDATE game_character_title_selection SET title=NULL,revision=revision+1 WHERE character_id=encode($1,'hex')::uuid AND title=ANY($2)")
                    .bind(character.as_bytes().as_slice()).bind(&expired).execute(&mut *tx).await?;
            }
            let granted = newly_eligible(facts, &earned, now_unix_ms);
            for title in &granted {
                let expiry = match qualify(*title, facts).lifetime { TitleLifetime::Until(value) => Some(value), _ => None };
                sqlx::query("INSERT INTO game_character_titles(character_id,title,earned_at_unix_ms,expires_at_unix_ms) VALUES(encode($1,'hex')::uuid,$2,$3,$4) ON CONFLICT(character_id,title) DO UPDATE SET earned_at_unix_ms=excluded.earned_at_unix_ms,expires_at_unix_ms=excluded.expires_at_unix_ms WHERE game_character_titles.expires_at_unix_ms<=excluded.earned_at_unix_ms")
                    .bind(character.as_bytes().as_slice()).bind(i16::from(title.id())).bind(now_unix_ms).bind(expiry)
                    .execute(&mut *tx).await?;
            }
            let revoked = revoked_conditional_titles(facts);
            if !revoked.is_empty() {
                // The selected reference is cleared first, so the revocation keeps the FK.
                sqlx::query("UPDATE game_character_title_selection SET title=NULL,revision=revision+1 WHERE character_id=encode($1,'hex')::uuid AND title=ANY($2)")
                    .bind(character.as_bytes().as_slice()).bind(&revoked).execute(&mut *tx).await?;
                sqlx::query("DELETE FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=ANY($2)")
                    .bind(character.as_bytes().as_slice()).bind(&revoked).execute(&mut *tx).await?;
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(granted))
        })).await?
    }

    /// Bounded native projection. A foreign target is disclosed only when the
    /// existing VIP/Friends owner records accepted consent for this viewer.
    pub async fn read_character_info(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        viewer: CharacterId,
        target: CharacterId,
        page: PageRequest,
        now_unix_ms: i64,
    ) -> Result<Vec<u8>, CharacterInfoReadError> {
        let catalogue = info_catalogue()?;
        let recovery = authority.record_for(self)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let allowed: bool = super::cyclopedia_character::character_visible(&mut tx, viewer, target).await?;
            if !allowed { return Ok(Err(CharacterInfoReadError::AuthorizationDenied)); }
            let row = read_info_summary(&mut tx, target, catalogue).await?;
            let deaths = sqlx::query("SELECT committed_at FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid AND committed_at BETWEEN $2 AND $3 ORDER BY committed_at DESC OFFSET $4 LIMIT $5")
                .bind(target.as_bytes().as_slice()).bind(now_unix_ms.saturating_sub(HISTORY_WINDOW_MS)).bind(now_unix_ms).bind(i64::from(page.offset)).bind(i64::from(page.limit)).fetch_all(&mut *tx).await?;
            // Include native credits and retained legacy evidence, once per death.
            let kills = sqlx::query("SELECT max(at) AS committed_at FROM (
                SELECT death_occurrence_id, committed_at AS at FROM game_character_player_kill_credits
                WHERE character_id=encode($1,'hex')::uuid AND committed_at BETWEEN $2 AND $3
                UNION ALL
                SELECT death_occurrence_id, floor(extract(epoch FROM committed_at)*1000)::bigint
                FROM game_character_unjustified_points WHERE character_id=encode($1,'hex')::uuid
                AND committed_at BETWEEN to_timestamp($2::double precision/1000) AND to_timestamp($3::double precision/1000)
                UNION ALL
                SELECT death_occurrence_id, occurred_at FROM game_guild_war_frags
                WHERE killer_character_id=encode($1,'hex')::uuid AND occurred_at BETWEEN $2 AND $3
            ) history GROUP BY death_occurrence_id ORDER BY committed_at DESC, death_occurrence_id DESC OFFSET $4 LIMIT $5")
                .bind(target.as_bytes().as_slice()).bind(now_unix_ms.saturating_sub(PVP_KILL_HISTORY_WINDOW_MS)).bind(now_unix_ms).bind(i64::from(page.offset)).bind(i64::from(page.limit)).fetch_all(&mut *tx).await?;
            use oteryn_protocol_oteryn::character_info::{CharacterInfoPage, CharacterSummary, HistoryEntry, ItemSummary};
            let count = |field: &str| -> Result<u32, sqlx::Error> {
                u32::try_from(row.try_get::<i64, _>(field)?)
                    .map_err(|error| sqlx::Error::Decode(Box::new(error)))
            };
            let history = |rows: &[sqlx::postgres::PgRow]| -> Result<Vec<HistoryEntry>, sqlx::Error> {
                rows.iter().map(|row| Ok(HistoryEntry {
                    occurred_at_unix_ms: row.try_get("committed_at")?,
                    counterpart: None,
                })).collect()
            };
            let projection = CharacterInfoPage {
                summary: CharacterSummary {
                    level: count("level")?,
                    experience: u64::try_from(row.try_get::<i64, _>("total_experience")?)
                        .map_err(|error| sqlx::Error::Decode(Box::new(error)))?,
                    achievement_points: count("achievements")?,
                    appearance_count: u16::try_from(count("appearances")?)
                        .map_err(|error| sqlx::Error::Decode(Box::new(error)))?,
                    items: ItemSummary {
                        inventory: count("inventory")?, depot: count("depot")?,
                        stash: count("stash")?, inboxes: count("inboxes")?,
                    },
                },
                deaths: history(&deaths)?, pvp_kills: history(&kills)?,
                earned_titles: Vec::new(), selected_title: None, next_offset: None,
            };
            if projection.bounded(page, now_unix_ms).is_none() {
                return Ok(Err(CharacterAuthorityError::Rejected.into()));
            }
            let mut bytes = vec![0];
            bytes.extend_from_slice(&row.try_get::<i64,_>("level")?.to_le_bytes());
            bytes.extend_from_slice(&row.try_get::<i64,_>("total_experience")?.to_le_bytes());
            for field in ["achievements", "appearances", "inventory", "depot", "stash", "inboxes"] { bytes.extend_from_slice(&row.try_get::<i64,_>(field)?.to_le_bytes()); }
            bytes.extend_from_slice(&(deaths.len() as u16).to_le_bytes());
            bytes.extend_from_slice(&(kills.len() as u16).to_le_bytes());
            super::db::commit_semantic_read(tx, deadline).await?;
            Ok(Ok(bytes))
        })).await?
    }
    /// Reads native qualification and earned state in the same fenced transaction,
    /// then clears a selection and conditional award under the owner's session fence.
    /// A consented foreign view only filters the returned title state.
    /// A page read cannot revoke a newer grant using an earlier facts snapshot.
    // Keep current authority, character/time and independently admitted world/cosmetic facts explicit.
    #[allow(clippy::too_many_arguments)]
    pub async fn read_and_requalify_character_titles(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        character: CharacterId,
        now_unix_ms: i64,
        cosmetics: Option<NativeCosmeticsView>,
        discovery: Option<DiscoveryRoster>,
    ) -> Result<CharacterTitleState, CharacterInfoReadError> {
        let requalify_self = character == fence.character_id;
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let sources = Sources::new(cosmetics, discovery);
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            super::db::lock_admission_relations(&mut tx).await?;
            let session = if requalify_self {
                super::character_progression::assert_session_fence(&mut tx, &fence, &node).await?
            } else {
                super::character_progression::observe_session_fence(&mut tx, &fence, &node).await?
            };
            if session.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected.into()));
            }
            if !requalify_self {
                let visible: bool = super::cyclopedia_character::character_visible(&mut tx, fence.character_id, character).await?;
                if !visible { return Ok(Err(CharacterInfoReadError::AuthorizationDenied)); }
            }
            let facts = read_title_facts(&mut tx, character, now_unix_ms, &sources, requalify_self).await?;
            let rows_sql = "SELECT title,expires_at_unix_ms FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND (expires_at_unix_ms IS NULL OR expires_at_unix_ms>$2) ORDER BY title FOR UPDATE";
            let rows = sqlx::query(if requalify_self { rows_sql } else { rows_sql.trim_end_matches(" FOR UPDATE") })
                .bind(character.as_bytes().as_slice()).bind(now_unix_ms).fetch_all(&mut *tx).await?;
            let revoked = revoked_conditional_titles(facts);
            let mut earned = Vec::with_capacity(rows.len());
            for row in rows {
                let title = match decode_title(row.try_get("title")?) { Ok(title) => title, Err(error) => return Ok(Err(error.into())) };
                if !revoked.contains(&i16::from(title.id())) {
                    earned.push((title, row.try_get("expires_at_unix_ms")?));
                }
            }
            let selection_sql = "SELECT title,revision FROM game_character_title_selection WHERE character_id=encode($1,'hex')::uuid FOR UPDATE";
            let selection = sqlx::query(if requalify_self { selection_sql } else { selection_sql.trim_end_matches(" FOR UPDATE") })
                .bind(character.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let (selected, mut revision) = match selection {
                Some(row) => {
                    let selected = match row.try_get::<Option<i16>, _>("title")? { Some(raw) => match decode_title(raw) { Ok(title) => Some(title), Err(error) => return Ok(Err(error.into())) }, None => None };
                    let revision = match u64::try_from(row.try_get::<i64, _>("revision")?) { Ok(value) => value, Err(_) => return Ok(Err(CharacterAuthorityError::Rejected.into())) };
                    (selected, revision)
                }
                None => (None, 0),
            };
            let qualified = qualified_selection(selected, facts, now_unix_ms)
                .filter(|title| earned.iter().any(|(earned, _)| earned == title));
            if !requalify_self {
                super::db::commit_semantic_read(tx, deadline).await?;
                return Ok(Ok(CharacterTitleState { earned, selected: qualified, revision }));
            }
            if selected.is_some() && qualified.is_none() {
                let next: i64 = sqlx::query_scalar("UPDATE game_character_title_selection SET title=NULL,revision=revision+1 WHERE character_id=encode($1,'hex')::uuid RETURNING revision")
                    .bind(character.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                revision = match u64::try_from(next) { Ok(value) => value, Err(_) => return Ok(Err(CharacterAuthorityError::Rejected.into())) };
            }
            // The selected reference is cleared first, then conditional earned state
            // is revoked in the same locked transaction (Global's manage(false)).
            if !revoked.is_empty() {
                sqlx::query("DELETE FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=ANY($2)")
                    .bind(character.as_bytes().as_slice()).bind(&revoked).execute(&mut *tx).await?;
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(CharacterTitleState { earned, selected: qualified, revision }))
        })).await?
    }

    /// Live command seam: qualification and its durable grant share the current session fence
    /// and transaction. In particular, Charm Points cannot be spent between a separate
    /// qualification read and this write. Content is prepared before entering the transaction.
    // Keep current authority, character/time and independently admitted world/cosmetic facts explicit.
    #[allow(clippy::too_many_arguments)]
    pub async fn qualify_and_unlock_character_title(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: CharacterTitle,
        now_unix_ms: i64,
        cosmetics: Option<NativeCosmeticsView>,
        discovery: Option<DiscoveryRoster>,
    ) -> Result<bool, CharacterAuthorityError> {
        if now_unix_ms < 0 {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let sources = Sources::new(cosmetics, discovery);
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            super::db::lock_admission_relations(&mut tx).await?;
            if super::character_progression::assert_session_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let facts = read_title_facts(&mut tx, fence.character_id, now_unix_ms, &sources, true).await?;
            let qualification = qualify(title, facts);
            if !valid_at(qualification, now_unix_ms) {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let expiry = match qualification.lifetime {
                TitleLifetime::Until(value) => Some(value),
                _ => None,
            };
            let expired: Option<i16> = sqlx::query_scalar("SELECT title FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=$2 AND expires_at_unix_ms<=$3 FOR UPDATE")
                .bind(fence.character_id.as_bytes().as_slice()).bind(i16::from(title.id())).bind(now_unix_ms)
                .fetch_optional(&mut *tx).await?;
            if let Some(expired) = expired {
                sqlx::query("UPDATE game_character_title_selection SET title=NULL,revision=revision+1 WHERE character_id=encode($1,'hex')::uuid AND title=$2")
                    .bind(fence.character_id.as_bytes().as_slice()).bind(expired).execute(&mut *tx).await?;
            }
            let changed = sqlx::query("INSERT INTO game_character_titles(character_id,title,earned_at_unix_ms,expires_at_unix_ms) VALUES(encode($1,'hex')::uuid,$2,$3,$4) ON CONFLICT(character_id,title) DO UPDATE SET earned_at_unix_ms=excluded.earned_at_unix_ms,expires_at_unix_ms=excluded.expires_at_unix_ms WHERE game_character_titles.expires_at_unix_ms<=excluded.earned_at_unix_ms")
                .bind(fence.character_id.as_bytes().as_slice()).bind(i16::from(title.id()))
                .bind(now_unix_ms).bind(expiry).execute(&mut *tx).await?.rows_affected() == 1;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(changed))
        })).await?
    }

    /// Trusted internal grant seam. Live client commands use
    /// [`Self::qualify_and_unlock_character_title`] so a request cannot supply qualification.
    pub async fn unlock_character_title(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: CharacterTitle,
        earned_at_unix_ms: i64,
        expires_at_unix_ms: Option<i64>,
    ) -> Result<bool, CharacterAuthorityError> {
        if earned_at_unix_ms < 0
            || expires_at_unix_ms.is_some_and(|expiry| expiry <= earned_at_unix_ms)
        {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let character = fence.character_id;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
            super::db::lock_admission_relations(&mut tx).await?;
            if super::character_progression::assert_session_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
                let changed = sqlx::query(
                    "INSERT INTO game_character_titles(character_id,title,earned_at_unix_ms,expires_at_unix_ms) \
                     VALUES(encode($1,'hex')::uuid,$2,$3,$4) ON CONFLICT DO NOTHING",
                )
                .bind(character.as_bytes().as_slice())
                .bind(i16::from(title.id()))
                .bind(earned_at_unix_ms)
                .bind(expires_at_unix_ms)
                .execute(&mut *tx)
                .await?
                .rows_affected() == 1;
                commit_semantic_transaction(tx, deadline).await?;
                Ok(Ok(changed))
            }))
            .await?
    }

    pub async fn select_character_title(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: Option<CharacterTitle>,
    ) -> Result<u64, CharacterAuthorityError> {
        match self
            .select_character_title_inner(authority, node, fence, title, None, None)
            .await?
        {
            TitleSelection::Selected(revision) => Ok(revision),
            TitleSelection::Ineligible(_) => Err(CharacterAuthorityError::Rejected),
        }
    }

    /// Client selection must reference an award still alive at the server's observation time
    /// (Crystal player_title.cpp:97-99 selects only an unlocked title).
    pub async fn select_character_title_at(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: Option<CharacterTitle>,
        now_unix_ms: i64,
        discovery: Option<DiscoveryRoster>,
    ) -> Result<u64, CharacterAuthorityError> {
        match self
            .select_character_title_outcome_at(
                authority,
                node,
                fence,
                title,
                now_unix_ms,
                discovery,
            )
            .await?
        {
            TitleSelection::Selected(revision) => Ok(revision),
            TitleSelection::Ineligible(_) => Err(CharacterAuthorityError::Rejected),
        }
    }

    /// Like `select_character_title_at`, but tells an unearned title apart from an
    /// authority failure under the same character/session fence.
    pub async fn select_character_title_outcome_at(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: Option<CharacterTitle>,
        now_unix_ms: i64,
        discovery: Option<DiscoveryRoster>,
    ) -> Result<TitleSelection, CharacterAuthorityError> {
        if now_unix_ms < 0 {
            return Err(CharacterAuthorityError::Rejected);
        }
        self.select_character_title_inner(
            authority,
            node,
            fence,
            title,
            Some(now_unix_ms),
            discovery.and_then(exploration::Source::new),
        )
        .await
    }

    async fn select_character_title_inner(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        title: Option<CharacterTitle>,
        now_unix_ms: Option<i64>,
        exploration: Option<exploration::Source>,
    ) -> Result<TitleSelection, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let character = fence.character_id;
        let exploration_title = now_unix_ms.is_some()
            && matches!(
                title,
                Some(CharacterTitle::DedicatedEntrepreneur | CharacterTitle::Globetrotter)
            );
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    super::db::lock_admission_relations(&mut tx).await?;
                    let fenced = if exploration_title {
                        // The non-key Character lock serializes Find and Shuffle
                        // while allowing the title tables' foreign key checks.
                        super::character_progression::assert_market_item_fence(&mut tx, &fence, &node).await?.is_ok()
                    } else {
                        super::character_progression::assert_session_fence(&mut tx, &fence, &node).await?.is_ok()
                    };
                    if !fenced {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    if let (Some(title), Some(now)) = (title, now_unix_ms) {
                        if exploration_title {
                            let Some(source) = exploration else { return Ok(Err(CharacterAuthorityError::Rejected)); };
                            let percent = source.read(&mut tx, character).await?;
                            let facts = TitleFacts {
                                explored_map_percent: percent,
                                all_map_areas_discovered: percent == 100,
                                ..TitleFacts::default()
                            };
                            if !valid_at(qualify(title, facts), now) {
                                return Ok(Err(CharacterAuthorityError::Rejected));
                            }
                        }
                        let earned: Option<i16> = sqlx::query_scalar("SELECT title FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=$2 AND (expires_at_unix_ms IS NULL OR expires_at_unix_ms>$3) FOR UPDATE")
                            .bind(character.as_bytes().as_slice()).bind(i16::from(title.id())).bind(now)
                            .fetch_optional(&mut *tx).await?;
                        if earned.is_none() { return Ok(Ok(TitleSelection::Ineligible(title))); }
                    }
                    let revision: i64 = sqlx::query_scalar(
                        "INSERT INTO game_character_title_selection(character_id,title,revision) \
                     VALUES(encode($1,'hex')::uuid,$2,1) ON CONFLICT(character_id) DO UPDATE \
                     SET title=EXCLUDED.title,revision=game_character_title_selection.revision+1 \
                     RETURNING revision",
                    )
                    .bind(character.as_bytes().as_slice())
                    .bind(title.map(|value| i16::from(value.id())))
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    let revision = match u64::try_from(revision) {
                        Ok(revision) => revision,
                        Err(_) => return Ok(Err(CharacterAuthorityError::Rejected)),
                    };
                    Ok(Ok(TitleSelection::Selected(revision)))
                })
            })
            .await?
    }
}

struct InfoCatalogue {
    keys: Vec<String>,
    points: Vec<i64>,
}

fn info_catalogue() -> Result<&'static InfoCatalogue, super::DurabilityError> {
    use oteryn_gameplay_progression::achievement_catalogue::{SHARDS, parse_shards};
    static CATALOGUE: std::sync::LazyLock<Option<InfoCatalogue>> = std::sync::LazyLock::new(|| {
        let (keys, points) = parse_shards(&SHARDS)
            .ok()?
            .into_iter()
            .map(|(key, entry)| (key, i64::from(entry.points)))
            .unzip();
        Some(InfoCatalogue { keys, points })
    });
    CATALOGUE
        .as_ref()
        .ok_or(super::DurabilityError::InvalidStoredState)
}

async fn read_info_summary(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    target: CharacterId,
    catalogue: &InfoCatalogue,
) -> Result<sqlx::postgres::PgRow, super::DurabilityError> {
    let world: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(world_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE").bind(target.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    let inventory = super::item_use::read_carried_inventory(
        tx,
        target,
        world
            .try_into()
            .map_err(|_| super::DurabilityError::InvalidStoredState)?,
        String::new(),
        String::new(),
    )
    .await
    .map_err(|error| match error {
        super::item_use::ItemUseError::Unavailable(error) => error,
        _ => super::DurabilityError::InvalidStoredState,
    })?;
    let inventory = i64::try_from(
        inventory.equipment.len()
            + inventory.nested.len()
            + inventory
                .backpack
                .as_ref()
                .map_or(0, |bag| 1 + bag.entries.len()),
    )
    .map_err(|_| super::DurabilityError::InvalidStoredState)?;
    Ok(sqlx::query("SELECT p.level,p.total_experience,(SELECT COALESCE(sum(c.points),0)::bigint FROM game_account_achievements a JOIN game_character_roots r ON r.account_id=a.account_id JOIN unnest($2::text[],$3::bigint[]) c(key,points) ON c.key=a.achievement_key WHERE r.character_id=encode($1,'hex')::uuid) AS achievements,(SELECT count(*) FROM game_account_appearance_unlocks a JOIN game_character_roots r ON r.account_id=a.account_id WHERE r.character_id=encode($1,'hex')::uuid) AS appearances,$4::bigint AS inventory,COALESCE((SELECT sum(committed)::bigint FROM game_character_depot_box_counters WHERE character_id=encode($1,'hex')::uuid),0) AS depot,COALESCE((SELECT committed::bigint FROM game_character_inbox_counters WHERE character_id=encode($1,'hex')::uuid),0) AS inboxes,COALESCE((SELECT sum(quantity)::bigint FROM game_character_stash_balances WHERE character_id=encode($1,'hex')::uuid),0) AS stash FROM game_character_progression_state p WHERE p.character_id=encode($1,'hex')::uuid")
                .bind(target.as_bytes().as_slice()).bind(&catalogue.keys).bind(&catalogue.points).bind(inventory).fetch_one(&mut **tx).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PAR-P12: stored ids stay readable after the Global rename, and both Global
    /// non-permanent conditional titles are revoked when their predicate fails.
    #[test]
    fn p12_stored_ids_decode_and_conditional_titles_revoke() {
        for (stored, title) in [
            (1, CharacterTitle::AdeptArmorer),
            (2, CharacterTitle::AdeptEnhancer),
            (3, CharacterTitle::Globetrotter),
            (4, CharacterTitle::ReigningDromeChampion),
            (5, CharacterTitle::PensiveWanderer),
        ] {
            assert!(matches!(decode_title(stored), Ok(decoded) if decoded == title));
        }
        // P12a appended titles widen the valid catalogue; the first unknown id follows it.
        for invalid in [
            0,
            oteryn_protocol_oteryn::character_info::TITLE_COUNT as i16 + 1,
            -1,
            256,
        ] {
            assert!(matches!(
                decode_title(invalid),
                Err(CharacterAuthorityError::Rejected)
            ));
        }
        // Q2=B appends the 26 class/category completion titles as conditional IDs 59–84.
        let mut revoked = vec![
            2, 3, 7, 19, 20, 21, 23, 24, 25, 26, 27, 29, 30, 31, 32, 33, 34, 35, 36, 38, 39, 41, 42,
        ];
        revoked.extend(59..=84);
        revoked.extend([89, 95]);
        assert_eq!(revoked_conditional_titles(TitleFacts::default()), revoked);
        let all = TitleFacts {
            explored_map_percent: 100,
            monk_pilgrimage: true,
            weapon_mastery: true,
            all_grade_three_mods: true,
            all_map_areas_discovered: true,
            drome_rota_top_five: true,
            next_rotation_unix_ms: Some(1),
            bank_balance: 100_000_000,
            level: 1000,
            world_leads: u16::MAX,
            guild_leader: true,
            bestiary_classes_complete: [true;
                oteryn_protocol_oteryn::character_info::BestiaryClass::COUNT],
            all_bestiary_complete: true,
            boss_categories_complete: [true; 3],
            all_bosses_complete: true,
            ..TitleFacts::default()
        };
        assert!(revoked_conditional_titles(all).is_empty());
        // A level-50 character keeps Trolltrasher and loses every higher level title.
        let low = TitleFacts {
            level: 50,
            ..TitleFacts::default()
        };
        assert!(!revoked_conditional_titles(low).contains(&42));
        assert!(revoked_conditional_titles(low).contains(&20));
    }
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

    async fn fixture(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<CharacterId, Box<dyn std::error::Error + Send + Sync>> {
        sqlx::raw_sql("CREATE TEMP TABLE game_character_roots(character_id uuid,account_id uuid,world_id uuid);
            CREATE TEMP TABLE game_character_progression_state(character_id uuid,level bigint,total_experience bigint);
            CREATE TEMP TABLE game_account_achievements(account_id uuid,achievement_key text);
            CREATE TEMP TABLE game_account_appearance_unlocks(account_id uuid);
            CREATE TEMP TABLE game_character_equipment_slots(character_id uuid,item_instance_id uuid,world_id uuid,slot smallint);
            CREATE TEMP TABLE game_item_container_slots(character_id uuid,item_instance_id uuid,world_id uuid);
            CREATE TEMP TABLE game_item_container_entries(parent_item_instance_id uuid,item_instance_id uuid,world_id uuid,placement_ordinal numeric,character_id uuid);
            CREATE TEMP TABLE game_item_nested_entries(parent_item_instance_id uuid,item_instance_id uuid,world_id uuid,placement_ordinal numeric);
            CREATE TEMP TABLE game_item_instances(item_instance_id uuid,lifecycle smallint,world_id uuid,definition_family text,definition_production_key text,definition_revision_ref text,quantity bigint);
            CREATE TEMP TABLE game_item_keys(item_instance_id uuid,key_number integer);
            CREATE TEMP TABLE game_item_fluid_states(item_instance_id uuid,fluid_subtype smallint);
            CREATE TEMP TABLE game_item_bindings(item_instance_id uuid);
            CREATE TEMP TABLE game_spell_item_temporal_schedules(item_instance_id uuid);
            CREATE TEMP TABLE game_spell_field_temporal_schedules(item_instance_id uuid);
            CREATE TEMP TABLE game_item_timed_states(item_instance_id uuid,charges bigint,remaining_ms bigint,deadline_at bigint);
            CREATE TEMP TABLE game_item_timed_definitions(definition_family text,definition_production_key text,definition_revision_ref text,full_charges bigint,full_remaining_ms bigint,lit_continuous boolean);
            CREATE TEMP TABLE game_character_depot_box_counters(character_id uuid,committed bigint);
            CREATE TEMP TABLE game_character_inbox_counters(character_id uuid,committed bigint);
            CREATE TEMP TABLE game_character_stash_balances(character_id uuid,quantity bigint);
            INSERT INTO game_character_roots VALUES('01020304-0506-7008-800a-0b0c0d0e0f01','01020304-0506-7008-800a-0b0c0d0e0f02','01020304-0506-7008-800a-0b0c0d0e0f03');
            INSERT INTO game_character_progression_state SELECT character_id,10,1000 FROM game_character_roots;").execute(&mut **tx).await?;
        Ok(CharacterId::from_bytes([
            1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
        ])?)
    }

    #[test]
    fn character_info_counts_complete_carried_graph() -> TestResult {
        std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
                use sqlx::Connection;
                let Ok(url) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()); };
                let mut connection = sqlx::PgConnection::connect(&url).await?;
                let mut tx = connection.begin().await?;
                let character = fixture(&mut tx).await?;
                sqlx::raw_sql("INSERT INTO game_item_instances SELECT ('00000000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,1,world_id,'Item','oteryn:item.tibia.i3031','1',99 FROM game_character_roots CROSS JOIN generate_series(1,5) n;
                    INSERT INTO game_item_container_slots SELECT character_id,'00000000-0000-7000-8000-000000000001',world_id FROM game_character_roots;
                    INSERT INTO game_item_container_entries SELECT '00000000-0000-7000-8000-000000000001','00000000-0000-7000-8000-000000000002',world_id,1,character_id FROM game_character_roots;
                    INSERT INTO game_item_nested_entries SELECT '00000000-0000-7000-8000-000000000002','00000000-0000-7000-8000-000000000003',world_id,1 FROM game_character_roots;
                    INSERT INTO game_character_equipment_slots SELECT character_id,'00000000-0000-7000-8000-000000000004',world_id,1 FROM game_character_roots;").execute(&mut *tx).await?;
                let row = read_info_summary(&mut tx, character, info_catalogue()?).await?;
                assert_eq!(row.try_get::<i64,_>("inventory")?, 4);
                Ok(())
            })
        })?.join().map_err(|_| "test thread panicked")?
    }

    #[test]
    fn character_info_sums_catalogue_achievement_points() -> TestResult {
        std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
                use sqlx::Connection;
                let Ok(url) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()); };
                let mut connection = sqlx::PgConnection::connect(&url).await?;
                let mut tx = connection.begin().await?;
                let character = fixture(&mut tx).await?;
                sqlx::query("INSERT INTO game_account_achievements SELECT account_id,'oteryn:achievement/teamplayer' FROM game_character_roots").execute(&mut *tx).await?;
                let row = read_info_summary(&mut tx, character, info_catalogue()?).await?;
                assert_eq!(row.try_get::<i64,_>("achievements")?, 2);
                Ok(())
            })
        })?.join().map_err(|_| "test thread panicked")?
    }
}
