//! PAR-P12c Cyclopedia character tabs: a read-only projection of the native owners. A foreign
//! target is disclosed under the same VIP consent rule as `read_character_info`.

#[path = "cyclopedia_character/achievements.rs"]
pub mod achievements;
mod guide;
#[path = "cyclopedia_character/profile.rs"]
pub mod profile;

#[path = "cyclopedia_character/combat.rs"]
pub mod combat;
#[path = "cyclopedia_character/offence.rs"]
pub mod offence;

#[path = "cyclopedia_character/items.rs"]
pub mod items;

use super::DurabilityRoot;
use super::character_authority::{CharacterAuthorityError, ReconciledCharacterAuthority};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use crate::domain::CharacterId;
use oteryn_protocol_oteryn::character_info::{
    HISTORY_WINDOW_MS, PVP_KILL_HISTORY_WINDOW_MS, PageRequest,
};
use oteryn_protocol_oteryn::cyclopedia_character::{
    CharacterTab, DeathDetails, EquippedItem, GeneralStats, KillStatus, StoreSummary, TabExtension,
    TabView, bounded_death_name, death_cause, pvp_kill_description, vocation_id,
};
use sqlx::Row;

pub(super) async fn character_visible(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    viewer: CharacterId,
    target: CharacterId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT $1=$2 OR EXISTS(
            SELECT 1 FROM game_vip_consents c
            JOIN game_character_roots v ON v.account_id=c.account_id AND v.world_id=c.world_id
            JOIN game_character_roots t ON t.character_id=c.character_id AND t.world_id=c.world_id
            WHERE v.character_id=encode($1,'hex')::uuid
              AND t.character_id=encode($2,'hex')::uuid AND c.consent=2)",
    )
    .bind(viewer.as_bytes().as_slice())
    .bind(target.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await
}

impl DurabilityRoot {
    /// Re-prove the current session and target visibility before releasing a retained reply.
    /// A profile reply (`profile`) re-proves the profile rule, which also admits friends.
    pub async fn authorize_retained_reply(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        viewer_fence: CurrentCharacterItemFence,
        target: Option<CharacterId>,
        profile: bool,
        badges: &[oteryn_protocol_oteryn::cyclopedia_character::Badge],
    ) -> Result<bool, CharacterAuthorityError> {
        let badges: Vec<i16> = badges.iter().map(|badge| i16::from(badge.id())).collect();
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if super::character_progression::observe_item_only_fence(tx, &viewer_fence, &node)
                    .await?
                    .is_err()
                {
                    return Ok(false);
                }
                let allowed = match target {
                    Some(target) => {
                        let visible = if profile {
                            profile::profile_visible(tx, viewer_fence.character_id, target).await?
                        } else {
                            character_visible(tx, viewer_fence.character_id, target).await?
                        };
                        if !visible {
                            false
                        } else if badges.is_empty() || target == viewer_fence.character_id {
                            true
                        } else {
                            let visible = profile::visible_badge_ids(tx, target, false).await?;
                            badges.iter().all(|badge| visible.contains(badge))
                        }
                    }
                    None => badges.is_empty(),
                };
                Ok(allowed)
            })
        })
        .await
        .map_err(Into::into)
    }
}

const GENERAL_STATS_SQL: &str = "SELECT p.level,p.total_experience,b.magic_level,b.fist_level,b.club_level,b.sword_level,b.axe_level,b.distance_level,b.shielding_level,b.fishing_level,b.stamina_minutes,b.offline_pool_s,b.vocation,l.health,l.mana, \
 EXISTS (SELECT 1 FROM game_character_promotions WHERE character_id=p.character_id) AS promoted \
 FROM game_character_progression_state p JOIN game_character_build_state b ON b.character_id=p.character_id \
 LEFT JOIN game_character_last_positions l ON l.character_id=p.character_id WHERE p.character_id=encode($1,'hex')::uuid";

/// Deaths in the history window, newest first. `killer` is the captured final blow (ordinal 0
/// when its kind matches the death classification), and `most_damage` is the captured top damage
/// dealer. Unjustified points and guild war frags supply the name-ordered PvP cause list; the
/// captured final blow and top dealer follow when the list does not hold that source yet.
const DEATHS_SQL: &str = "SELECT d.committed_at,d.level_before, \
 COALESCE(k.name,'') AS killer, COALESCE(m.name,'') AS most_damage, \
 EXISTS(SELECT 1 FROM game_character_unjustified_points u WHERE u.death_occurrence_id=d.death_occurrence_id) AS unjustified, \
 ARRAY(WITH pvp AS MATERIALIZED (SELECT r.character_id,r.name FROM (SELECT u.character_id AS killer FROM game_character_unjustified_points u WHERE u.death_occurrence_id=d.death_occurrence_id \
   UNION SELECT f.killer_character_id FROM game_guild_war_frags f WHERE f.death_occurrence_id=d.death_occurrence_id) p JOIN game_character_roots r ON r.character_id=p.killer) \
   SELECT s.name FROM (SELECT 0 AS part,pvp.name FROM pvp \
     UNION ALL SELECT 1,k.name WHERE k.name IS NOT NULL AND NOT EXISTS(SELECT 1 FROM pvp WHERE pvp.character_id=k.character_id) \
     UNION ALL SELECT 2,m.name WHERE m.name IS NOT NULL AND m.ordinal IS DISTINCT FROM k.ordinal AND NOT EXISTS(SELECT 1 FROM pvp WHERE pvp.character_id=m.character_id)) s ORDER BY s.part,s.name) AS killers \
 FROM game_character_death_receipts d \
 LEFT JOIN game_public_death_classifications c ON c.death_occurrence_id=d.death_occurrence_id \
 LEFT JOIN game_public_death_killers k ON k.death_occurrence_id=c.death_occurrence_id AND k.ordinal=0 \
   AND ((k.kind='creature' AND c.killer_key=k.creature_key) OR (k.kind='player' AND c.killer_key='player')) \
 LEFT JOIN game_public_death_killers m ON m.death_occurrence_id=c.death_occurrence_id AND m.ordinal=c.most_damage_ordinal \
 WHERE d.character_id=encode($1,'hex')::uuid AND d.committed_at BETWEEN $2 AND $3 ORDER BY d.committed_at DESC,d.death_occurrence_id DESC OFFSET $4 LIMIT $5";

/// PvP kills in the history window, newest first. A guild war frag wins over unjustified
/// points for the same death (Crystal reports one status per kill).
const KILLS_SQL: &str = "SELECT k.at,k.status,r.name FROM (SELECT DISTINCT ON (death) death,at,status,victim FROM ( \
   SELECT f.death_occurrence_id AS death,f.occurred_at AS at,2::smallint AS status,f.victim_character_id AS victim FROM game_guild_war_frags f WHERE f.killer_character_id=encode($1,'hex')::uuid \
   UNION ALL SELECT u.death_occurrence_id,floor(extract(epoch FROM u.committed_at)*1000)::bigint,1::smallint,u.victim_character_id FROM game_character_unjustified_points u WHERE u.character_id=encode($1,'hex')::uuid \
 ) a ORDER BY death,status DESC) k JOIN game_character_roots r ON r.character_id=k.victim \
 WHERE k.at BETWEEN $2 AND $3 ORDER BY k.at DESC,k.death DESC OFFSET $4 LIMIT $5";

const ACHIEVEMENTS_SQL: &str = "SELECT (SELECT count(*) FROM game_account_achievements a JOIN game_character_roots r ON r.account_id=a.account_id WHERE r.character_id=encode($1,'hex')::uuid) AS total, \
 ARRAY(SELECT a.achievement_key FROM game_account_achievements a JOIN game_character_roots r ON r.account_id=a.account_id WHERE r.character_id=encode($1,'hex')::uuid ORDER BY a.achievement_key OFFSET $2 LIMIT $3) AS keys";

const APPEARANCES_SQL: &str = "SELECT (SELECT count(*) FROM game_account_appearance_unlocks a JOIN game_character_roots r ON r.account_id=a.account_id WHERE r.character_id=encode($1,'hex')::uuid) AS total, \
 ARRAY(SELECT a.unlock_key FROM game_account_appearance_unlocks a JOIN game_character_roots r ON r.account_id=a.account_id WHERE r.character_id=encode($1,'hex')::uuid ORDER BY a.unlock_key OFFSET $2 LIMIT $3) AS keys";

// One immutable receipt per delivered furniture piece, including kits already unwrapped.
// The binding's character index bounds the scan to this buyer. Exclude restore conflicts.
const PURCHASED_FURNITURE_SQL: &str = r#"
SELECT count(*) FROM game_item_bindings b
JOIN game_character_roots c USING (character_id,world_id)
JOIN game_house_store_kits k ON k.item_instance_id=b.item_instance_id
JOIN store_delivery_receipts r ON r.operation_id=k.operation_id AND r.item_instance_id=b.item_instance_id
WHERE b.character_id=encode($1,'hex')::uuid AND b.cause='STORE_PURCHASE'
  AND r.character_id=b.character_id AND r.account_id=c.account_id AND r.world_id=b.world_id
  AND r.result='COMMITTED'
  AND NOT EXISTS (SELECT 1 FROM game_store_restore_conflicts f
                  WHERE f.delivery_operation_id=r.operation_id OR f.operation_id=r.operation_id)
"#;

const STORE_SUMMARY_SQL: &str = "WITH me AS (SELECT account_id,world_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid) SELECT \
 ARRAY(SELECT blessing_key FROM game_character_blessings WHERE character_id=encode($1,'hex')::uuid ORDER BY blessing_key) AS blessings, \
 (SELECT count(*) FROM game_account_prey_unlocks u JOIN me ON me.account_id=u.account_id AND me.world_id=u.world_id) AS prey_slots, \
 COALESCE((SELECT w.balance FROM game_account_prey_wildcards w JOIN me ON me.account_id=w.account_id AND me.world_id=w.world_id),0)::bigint AS wildcards, \
 (SELECT count(*) FROM game_house_hirelings WHERE owner_character_id=encode($1,'hex')::uuid) AS hirelings";

const INSPECTION_SQL: &str = "SELECT s.slot,i.definition_production_key,i.quantity FROM game_character_equipment_slots s JOIN game_item_instances i ON i.item_instance_id=s.item_instance_id WHERE s.character_id=encode($1,'hex')::uuid ORDER BY s.slot";

fn narrow<T: TryFrom<i64>>(value: i64) -> Result<T, sqlx::Error> {
    T::try_from(value).map_err(|_| sqlx::Error::Decode("cyclopedia value out of range".into()))
}

impl DurabilityRoot {
    /// Self-only credit history under the current session fence, ordered by death commit.
    pub async fn read_player_kill_credits(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        page: PageRequest,
    ) -> Result<
        Vec<oteryn_protocol_oteryn::cyclopedia_character::kill_credits::PlayerKillCredit>,
        CharacterAuthorityError,
    > {
        use oteryn_protocol_oteryn::cyclopedia_character::kill_credits::PlayerKillCredit;
        let Some(page) = PageRequest::new(page.offset, page.limit) else {
            return Err(CharacterAuthorityError::Rejected);
        };
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            if super::character_progression::observe_session_fence(tx, &fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let rows = sqlx::query(
                "SELECT uuid_send(k.death_occurrence_id) AS occurrence,
                        uuid_send(d.character_id) AS victim, k.committed_at, k.final_blow
                 FROM game_character_player_kill_credits k
                 JOIN game_character_death_receipts d USING (death_occurrence_id)
                 WHERE k.character_id=encode($1,'hex')::uuid
                   AND k.committed_at >= floor(extract(epoch FROM statement_timestamp())*1000)::bigint-$2
                 ORDER BY k.committed_at DESC,k.death_occurrence_id DESC OFFSET $3 LIMIT $4",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(PVP_KILL_HISTORY_WINDOW_MS)
            .bind(i64::from(page.offset))
            .bind(i64::from(page.limit))
            .fetch_all(&mut **tx).await?;
            let credits = rows.into_iter().map(|row| {
                let occurrence: Vec<u8> = row.try_get("occurrence")?;
                let victim: Vec<u8> = row.try_get("victim")?;
                Ok(PlayerKillCredit {
                    occurrence: occurrence.try_into().map_err(|_| super::DurabilityError::InvalidStoredState)?,
                    victim: victim.try_into().map_err(|_| super::DurabilityError::InvalidStoredState)?,
                    at_unix_ms: row.try_get("committed_at")?,
                    final_blow: row.try_get("final_blow")?,
                })
            }).collect::<Result<Vec<_>, super::DurabilityError>>()?;
            Ok(Ok(credits))
        })).await?
    }

    /// PAR-P12c (Crystal `ProtocolGame::sendCyclopediaCharacter*`, `protocolgame.cpp:4372-4817`):
    /// one tab of `target`'s character window as `viewer` may see it.
    #[allow(
        clippy::too_many_arguments,
        reason = "the current viewer fence and target remain explicit at the durable privacy boundary"
    )]
    pub async fn read_cyclopedia_character_tab(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        viewer_fence: CurrentCharacterItemFence,
        target: CharacterId,
        tab: CharacterTab,
        page: PageRequest,
        now_unix_ms: i64,
    ) -> Result<TabView, CharacterAuthorityError> {
        self.read_cyclopedia_character_tab_extended(
            authority,
            node,
            viewer_fence,
            target,
            tab,
            page,
            now_unix_ms,
        )
        .await
        .map(|(view, _)| view)
    }

    /// [`Self::read_cyclopedia_character_tab`] with every extension field the tab carries
    /// (capability 487 vocation id, capability 488 death details); the caller keeps only the
    /// fields its session selected.
    #[allow(
        clippy::too_many_arguments,
        reason = "the current viewer fence and target remain explicit at the durable privacy boundary"
    )]
    pub async fn read_cyclopedia_character_tab_extended(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        viewer_fence: CurrentCharacterItemFence,
        target: CharacterId,
        tab: CharacterTab,
        page: PageRequest,
        now_unix_ms: i64,
    ) -> Result<(TabView, TabExtension), CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let viewer = viewer_fence.character_id;
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            if super::character_progression::observe_item_only_fence(tx, &viewer_fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let allowed: bool = character_visible(tx, viewer, target).await?;
            if !allowed { return Ok(Err(CharacterAuthorityError::Rejected)); }
            let id = target.as_bytes().to_vec();
            let (offset, limit) = (i64::from(page.offset), i64::from(page.limit));
            let mut extension = TabExtension::default();
            let view = match tab {
                CharacterTab::GeneralStats => {
                    let Some(row) = sqlx::query(GENERAL_STATS_SQL).bind(&id).fetch_optional(&mut **tx).await? else {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    };
                    let mut skills = [0; 7];
                    for (slot, field) in skills.iter_mut().zip(["fist_level", "club_level", "sword_level", "axe_level", "distance_level", "shielding_level", "fishing_level"]) {
                        *slot = narrow(i64::from(row.try_get::<i32, _>(field)?))?;
                    }
                    let vitals = match (row.try_get::<Option<i32>, _>("health")?, row.try_get::<Option<i32>, _>("mana")?) {
                        (Some(health), Some(mana)) => Some((narrow(i64::from(health))?, narrow(i64::from(mana))?)),
                        _ => None,
                    };
                    let vocation: String = row.try_get("vocation")?;
                    let vocation = if row.try_get("promoted")? {
                        match vocation.as_str() {
                            "druid" => "elder_druid",
                            "sorcerer" => "master_sorcerer",
                            "knight" => "elite_knight",
                            "paladin" => "royal_paladin",
                            "monk" => "exalted_monk",
                            stored => stored,
                        }
                    } else {
                        vocation.as_str()
                    };
                    extension.vocation_id = Some(vocation_id(vocation)
                        .ok_or_else(|| sqlx::Error::Decode("stored cyclopedia vocation".into()))?);
                    TabView::GeneralStats(GeneralStats {
                        experience: narrow(row.try_get::<i64, _>("total_experience")?)?,
                        level: narrow(row.try_get::<i64, _>("level")?)?,
                        magic_level: narrow(i64::from(row.try_get::<i32, _>("magic_level")?))?,
                        skills,
                        stamina_minutes: narrow(i64::from(row.try_get::<i32, _>("stamina_minutes")?))?,
                        offline_training_minutes: narrow(i64::from(row.try_get::<i32, _>("offline_pool_s")?) / 60)?,
                        last_vitals: vitals,
                    })
                }
                CharacterTab::RecentDeaths => {
                    let window = now_unix_ms.saturating_sub(HISTORY_WINDOW_MS);
                    let rows = sqlx::query(DEATHS_SQL).bind(&id).bind(window).bind(now_unix_ms).bind(offset).bind(limit).fetch_all(&mut **tx).await?;
                    let mut entries = Vec::with_capacity(rows.len());
                    let mut details = Vec::with_capacity(rows.len());
                    for row in rows {
                        let level: i64 = row.try_get("level_before")?;
                        let killer: String = row.try_get("killer")?;
                        let most_damage: String = row.try_get("most_damage")?;
                        details.push(DeathDetails {
                            level: narrow(level)?,
                            killer: bounded_death_name(&killer),
                            most_damage: bounded_death_name(&most_damage),
                            unjustified: row.try_get("unjustified")?,
                        });
                        let killers: Vec<String> = row.try_get("killers")?;
                        entries.push((row.try_get("committed_at")?, death_cause(narrow(level)?, &killers)));
                    }
                    extension.deaths = Some(details);
                    TabView::RecentDeaths(entries)
                }
                CharacterTab::RecentPvpKills => {
                    let window = now_unix_ms.saturating_sub(PVP_KILL_HISTORY_WINDOW_MS);
                    let rows = sqlx::query(KILLS_SQL).bind(&id).bind(window).bind(now_unix_ms).bind(offset).bind(limit).fetch_all(&mut **tx).await?;
                    let mut entries = Vec::with_capacity(rows.len());
                    for row in rows {
                        let status = if row.try_get::<i16, _>("status")? == 2 { KillStatus::GuildWar } else { KillStatus::Unjustified };
                        let victim: String = row.try_get("name")?;
                        entries.push((row.try_get("at")?, status, pvp_kill_description(&victim)));
                    }
                    TabView::RecentPvpKills(entries)
                }
                CharacterTab::Achievements | CharacterTab::Appearances => {
                    let sql = if tab == CharacterTab::Achievements { ACHIEVEMENTS_SQL } else { APPEARANCES_SQL };
                    let row = sqlx::query(sql).bind(&id).bind(offset).bind(limit).fetch_one(&mut **tx).await?;
                    let total = narrow(row.try_get::<i64, _>("total")?)?;
                    let keys = row.try_get("keys")?;
                    if tab == CharacterTab::Achievements { TabView::Achievements { total, keys } } else { TabView::Appearances { total, keys } }
                }
                CharacterTab::StoreSummary => {
                    let row = sqlx::query(STORE_SUMMARY_SQL).bind(&id).fetch_one(&mut **tx).await?;
                    TabView::StoreSummary(StoreSummary {
                        purchased_furniture: if viewer == target {
                            let count: i64 = sqlx::query_scalar(PURCHASED_FURNITURE_SQL).bind(&id).fetch_one(&mut **tx).await?;
                            Some(narrow(count)?)
                        } else { None },
                        blessings: row.try_get("blessings")?,
                        permanent_prey_slots: narrow(row.try_get::<i64, _>("prey_slots")?)?,
                        prey_wildcards: narrow(row.try_get::<i64, _>("wildcards")?)?,
                        hirelings: narrow(row.try_get::<i64, _>("hirelings")?)?,
                    })
                }
                CharacterTab::Inspection => {
                    let rows = sqlx::query(INSPECTION_SQL).bind(&id).fetch_all(&mut **tx).await?;
                    let mut items = Vec::with_capacity(rows.len());
                    for row in rows {
                        items.push(EquippedItem {
                            slot: narrow(i64::from(row.try_get::<i16, _>("slot")?))?,
                            definition: row.try_get("definition_production_key")?,
                            quantity: narrow(row.try_get::<i64, _>("quantity")?)?,
                        });
                    }
                    TabView::Inspection(items)
                }
                CharacterTab::Offence | CharacterTab::Defence | CharacterTab::Misc => {
                    let bytes: Option<Vec<u8>> = sqlx::query_scalar(
                        "SELECT CASE $2 WHEN 8 THEN offence WHEN 9 THEN defence WHEN 10 THEN misc END \
                         FROM game_character_cyclopedia_combat WHERE character_id=encode($1,'hex')::uuid",
                    ).bind(&id).bind(i32::from(tab as u8)).fetch_optional(&mut **tx).await?;
                    let Some(bytes) = bytes else {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    };
                    let value = oteryn_protocol_oteryn::cyclopedia_character::combat::CombatStats::decode(&bytes)
                        .map_err(|_| sqlx::Error::Decode("stored cyclopedia combat tab".into()))?;
                    if value.tab() != tab {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    TabView::Combat(value)
                }
            };
            Ok(Ok((view, extension)))
        })).await?
    }
}
