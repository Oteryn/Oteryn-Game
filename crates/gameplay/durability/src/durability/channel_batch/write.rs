//! The statements of one save: one per table for all its Characters.
//!
//! Every value of the save is bound once as JSON and read as rows with `jsonb_to_recordset`.
//! There is no savepoint and no SQL function with an exception block, so all rows of a save
//! carry the transaction id of its number.
use super::super::DurabilityError;
use super::super::character_authority::starter_revision_is_current_or_registered;
use super::super::character_build::DurableBuildState;
use super::super::character_progression::{numeric_u64, stored_context_matches, uuid_text};
use super::super::offline_training_state::OfflineTrainingState;
use super::bestiary::{completed_races, write_bestiary};
use super::{
    ChannelBatch, CharacterSave, ConditionValue, ExperienceGroup, KillFacts, SaveRefusal,
    SaveRefusalReason, SavedBatch, SavedTraining, TrainingChange,
};
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::RuntimeScopeRefV1;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgRow;
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

pub(super) type Written<T> = Result<T, DurabilityError>;

/// Why the statements stopped. It leaves the transaction beside the error that rolls it back.
#[derive(Debug, Clone)]
pub(super) enum Stopped {
    /// The name of the check that found another owner.
    LostRight(&'static str),
    Refused(SaveRefusal),
}

#[derive(Clone, Default)]
pub(super) struct Stop(Arc<Mutex<Option<Stopped>>>);

impl Stop {
    /// Remember the reason and answer the error that ends the transaction.
    pub(super) fn set(&self, reason: Stopped) -> DurabilityError {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
        DurabilityError::CommitRejected
    }

    pub(super) fn take(&self) -> Option<Stopped> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Go on only when no Character is refused for `reason`.
    fn none_refused(&self, characters: Vec<CharacterId>, reason: SaveRefusalReason) -> Written<()> {
        if characters.is_empty() {
            return Ok(());
        }
        Err(self.set(Stopped::Refused(SaveRefusal {
            characters,
            item: None,
            reason,
        })))
    }
}

pub(super) fn uuid(bytes: &[u8; 16]) -> String {
    hex(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            // Writing to a String cannot fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// The text form of a BYTEA value.
pub(super) fn bytea(bytes: &[u8]) -> String {
    format!("\\x{}", hex(bytes))
}

/// The stored root of one Character, locked, with the revision this save has reached.
pub(super) struct Root {
    revision: u64,
}

/// Write everything after the number of the save. The caller holds the recovery fence, the
/// admission relation locks, the row of the scope and the scope and node fence.
pub(super) async fn write_batch(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    stop: &Stop,
) -> Written<SavedBatch> {
    let accounts = lock_sessions(tx, batch, stop).await?;
    let mut roots = lock_roots(tx, batch, &accounts, stop).await?;
    check_progression(tx, batch, &roots, stop).await?;
    write_experience(tx, batch, &mut roots).await?;
    write_bestiary(tx, batch, &mut roots).await?;
    write_training(tx, batch, &mut roots, stop).await?;
    write_kills(tx, &batch.kills).await?;
    write_positions(tx, batch).await?;
    write_conditions(tx, batch).await?;
    saved_training(tx, batch).await
}

pub(super) fn ids(characters: impl Iterator<Item = CharacterId>) -> Vec<String> {
    characters.map(|id| uuid(id.as_bytes())).collect()
}

pub(super) fn row_character(row: &PgRow) -> Written<CharacterId> {
    CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

/// The live session, lease and scope of every Character, as the single writers check them,
/// without the connection generation. The answer is the account of each session.
async fn lock_sessions(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    stop: &Stop,
) -> Written<BTreeMap<CharacterId, String>> {
    let sessions: Vec<Value> = batch
        .characters
        .iter()
        .map(|save| {
            json!({
                "c": uuid(save.session.character.as_bytes()),
                "g": uuid(save.session.game_session.as_bytes()),
                "l": save.session.lease_generation.to_string(),
            })
        })
        .collect();
    let (kind, place) = match batch.scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => (1_i16, uuid(channel_id.as_bytes())),
        RuntimeScopeRefV1::Instance { instance_id, .. } => (2, uuid(&instance_id)),
    };
    let rows = sqlx::query(
        "SELECT s.character_id::text AS character_id, s.account_id::text AS account_id \
           FROM jsonb_to_recordset($1) AS r(c uuid, g uuid, l numeric) \
           JOIN game_durability_reconnect_sessions s \
             ON s.game_session_id = r.g AND s.character_id = r.c \
            AND s.character_lease_generation = r.l \
           JOIN game_durability_admission_character_guards c \
             ON c.character_id = s.character_id AND c.account_id = s.account_id \
            AND c.world_id = s.world_id AND c.eligible AND c.lease_generation = r.l \
            AND c.holder_game_session_id = s.game_session_id \
           JOIN game_durability_admission_account_guards a \
             ON a.account_id = c.account_id AND a.presence_character_id = c.character_id \
            AND a.holder_game_session_id = c.holder_game_session_id \
          WHERE s.world_id = $2::text::uuid AND s.runtime_scope_world_id = s.world_id \
            AND s.runtime_scope_kind = $3 \
            AND CASE WHEN $3 = 1 THEN s.runtime_scope_channel_id ELSE s.runtime_scope_instance_id END \
                = $4::text::uuid \
            AND CASE WHEN $3 = 1 THEN s.runtime_scope_instance_id ELSE s.runtime_scope_channel_id END \
                IS NULL \
            AND s.runtime_scope_house_key IS NULL \
            AND s.scope_ownership_generation = $5::text::numeric(20,0) \
            AND s.session_state IN (1,2) \
            AND ($3 = 1 OR COALESCE(game_activity_session_origin_valid( \
                    s.game_session_id, s.character_id), false)) \
          ORDER BY s.character_id FOR SHARE OF s",
    )
    .bind(Value::from(sessions))
    .bind(uuid(batch.scope.world_id().as_bytes()))
    .bind(kind)
    .bind(place)
    .bind(batch.generation.get().to_string())
    .fetch_all(&mut **tx)
    .await?;
    let mut accounts = BTreeMap::new();
    for row in &rows {
        accounts.insert(row_character(row)?, row.try_get("account_id")?);
    }
    stop.none_refused(
        missing(batch, |character| accounts.contains_key(&character)),
        SaveRefusalReason::SessionEnded,
    )?;
    Ok(accounts)
}

fn missing(batch: &ChannelBatch, found: impl Fn(CharacterId) -> bool) -> Vec<CharacterId> {
    batch
        .characters
        .iter()
        .map(|save| save.session.character)
        .filter(|character| !found(*character))
        .collect()
}

/// Every root in Character order, live and of this account and World. A Character whose
/// progression moves on in this save has to be of the current content too.
async fn lock_roots(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    accounts: &BTreeMap<CharacterId, String>,
    stop: &Stop,
) -> Written<BTreeMap<CharacterId, Root>> {
    let rows = sqlx::query(
        "SELECT character_id::text AS character_id, account_id::text AS account_id, \
                character_revision::text AS character_revision, profile_revision, \
                ruleset_revision, content_revision, starter_template_revision \
           FROM game_character_roots \
          WHERE character_id = ANY($1::text[]::uuid[]) AND world_id = $2::text::uuid \
            AND lifecycle = 1 \
          ORDER BY game_character_roots.character_id FOR UPDATE",
    )
    .bind(ids(batch
        .characters
        .iter()
        .map(|save| save.session.character)))
    .bind(uuid(batch.scope.world_id().as_bytes()))
    .fetch_all(&mut **tx)
    .await?;
    let current = sqlx::query(
        "SELECT profile_revision, ruleset_revision, content_revision, starter_template_revision \
           FROM game_character_interpretations \
          ORDER BY interpretation_revision DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DurabilityError::InvalidStoredState)?;
    let current_starter: String = current.try_get("starter_template_revision")?;
    let progressing = batch.progressing();
    let mut starters = BTreeMap::new();
    let (mut roots, mut stale) = (BTreeMap::new(), Vec::new());
    for row in &rows {
        let character = row_character(row)?;
        if accounts.get(&character) != Some(&row.try_get("account_id")?) {
            continue;
        }
        let mut same = true;
        for column in ["profile_revision", "ruleset_revision", "content_revision"] {
            same &= row.try_get::<String, _>(column)? == current.try_get::<String, _>(column)?;
        }
        let starter: String = row.try_get("starter_template_revision")?;
        let known = match starters.get(&starter) {
            Some(known) => *known,
            None => {
                let known = starter_revision_is_current_or_registered(
                    tx,
                    batch.scope.world_id().as_bytes(),
                    &starter,
                    &current_starter,
                )
                .await?;
                starters.insert(starter, known);
                known
            }
        };
        // A place, HP and conditions mean the same under every content revision. To refuse them
        // would end a session that nothing is wrong with.
        if progressing.contains(&character) && (!same || !known) {
            stale.push(character);
        }
        roots.insert(
            character,
            Root {
                revision: numeric_u64(row, "character_revision")?,
            },
        );
    }
    stop.none_refused(
        missing(batch, |character| roots.contains_key(&character)),
        SaveRefusalReason::SessionEnded,
    )?;
    stop.none_refused(stale, SaveRefusalReason::ContextChanged)?;
    Ok(roots)
}

/// Lock the progression of every Character that moves on, and compare what is stored with what
/// this play started from.
async fn check_progression(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    roots: &BTreeMap<CharacterId, Root>,
    stop: &Stop,
) -> Written<()> {
    let progressing = batch.progressing();
    let changed: BTreeMap<CharacterId, &CharacterSave> = batch
        .characters
        .iter()
        .filter(|save| progressing.contains(&save.session.character))
        .map(|save| (save.session.character, save))
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    let rows = sqlx::query(
        "SELECT character_id::text AS character_id, \
                character_revision::text AS character_revision, level, total_experience, \
                profile_revision, ruleset_revision, content_revision, simulation_revision, \
                evidence_revision, declaration_revision, policy_revision, reward_revision \
           FROM game_character_progression_state \
          WHERE character_id = ANY($1::text[]::uuid[]) \
          ORDER BY game_character_progression_state.character_id FOR UPDATE",
    )
    .bind(ids(changed.keys().copied()))
    .fetch_all(&mut **tx)
    .await?;
    let pending: Vec<String> = sqlx::query_scalar(
        "SELECT character_id::text FROM game_character_pending_respawns \
          WHERE character_id = ANY($1::text[]::uuid[])",
    )
    .bind(ids(changed.keys().copied()))
    .fetch_all(&mut **tx)
    .await?;
    let mut waiting = Vec::with_capacity(pending.len());
    for id in &pending {
        waiting.push(
            CharacterId::from_bytes(uuid_text(id)?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        );
    }
    stop.none_refused(waiting, SaveRefusalReason::RespawnPending)?;
    let credited: BTreeSet<CharacterId> = batch
        .kills
        .iter()
        .filter(|kill| kill.bestiary.is_some())
        .map(|kill| kill.principal)
        .collect();
    let (mut found, mut context, mut values) = (Vec::new(), Vec::new(), Vec::new());
    for row in &rows {
        let character = row_character(row)?;
        let Some((save, root)) = changed.get(&character).zip(roots.get(&character)) else {
            return Err(DurabilityError::InvalidStoredState);
        };
        found.push(character);
        if numeric_u64(row, "character_revision")? != root.revision {
            return Err(DurabilityError::InvalidStoredState);
        }
        if save.experience.is_some() || credited.contains(&character) {
            let Some(rules) = &batch.rules else {
                return Err(DurabilityError::InvalidStoredState);
            };
            if !stored_context_matches(
                row,
                rules.context(),
                rules.policy_revision(),
                rules.reward_revision(),
            ) {
                context.push(character);
            } else if let Some(group) = &save.experience
                && (row.try_get::<i64, _>("level")? != i64::from(group.before.level)
                    || row.try_get::<i64, _>("total_experience")? != group.before.total)
            {
                values.push(character);
            }
        }
        if let Some(training) = &save.training
            && row.try_get::<String, _>("content_revision")? != training.content_revision
        {
            context.push(character);
        }
    }
    let absent = changed
        .keys()
        .copied()
        .filter(|character| !found.contains(character))
        .collect();
    stop.none_refused(absent, SaveRefusalReason::ContextChanged)?;
    context.dedup();
    stop.none_refused(context, SaveRefusalReason::ContextChanged)?;
    stop.none_refused(values, SaveRefusalReason::ValuesChanged)
}

/// Raise the revision of the root and of its progression row by one for each Character in
/// `rows`, and write the level and total where the row has them.
pub(super) async fn advance_revision(
    tx: &mut Transaction<'_, Postgres>,
    rows: &Value,
) -> Written<()> {
    let expected = rows.as_array().map_or(0, Vec::len);
    for statement in [
        "UPDATE game_character_roots t SET character_revision = x.v1 \
           FROM jsonb_to_recordset($1) AS x(c uuid, v0 numeric, v1 numeric) \
          WHERE t.character_id = x.c AND t.character_revision = x.v0",
        "UPDATE game_character_progression_state t \
            SET character_revision = x.v1, level = COALESCE(x.l1, t.level), \
                total_experience = COALESCE(x.e1, t.total_experience) \
           FROM jsonb_to_recordset($1) AS x(c uuid, v0 numeric, v1 numeric, l1 bigint, e1 bigint) \
          WHERE t.character_id = x.c AND t.character_revision = x.v0",
    ] {
        let updated = sqlx::query(statement).bind(rows).execute(&mut **tx).await?;
        if usize::try_from(updated.rows_affected()).ok() != Some(expected) {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    Ok(())
}

/// The next revision of `character`, as the pair before and after.
pub(super) fn step(
    roots: &mut BTreeMap<CharacterId, Root>,
    character: CharacterId,
) -> Written<(u64, u64)> {
    let root = roots
        .get_mut(&character)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let before = root.revision;
    root.revision = before
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)?;
    Ok((before, root.revision))
}

async fn write_experience(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    roots: &mut BTreeMap<CharacterId, Root>,
) -> Written<()> {
    let Some(rules) = &batch.rules else {
        return Ok(());
    };
    let policy = rules
        .digest()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let (mut receipts, mut rewards) = (Vec::new(), Vec::new());
    for save in &batch.characters {
        let Some(group) = &save.experience else {
            continue;
        };
        let character = uuid(save.session.character.as_bytes());
        let (before, after) = step(roots, save.session.character)?;
        receipts.push(json!({
            "c": character,
            "v0": before.to_string(),
            "v1": after.to_string(),
            "g": uuid(group.occurrence.as_bytes()),
            "b": bytea(&group_binding(save.session.character, group, &policy)),
            "l0": group.before.level,
            "l1": group.after.level,
            "e0": group.before.total,
            "e1": group.after.total,
        }));
        rewards.extend(group.rewards.iter().map(|(occurrence, amount)| {
            json!({
                "o": uuid(occurrence.as_bytes()),
                "g": uuid(group.occurrence.as_bytes()),
                "c": character,
                "a": amount,
            })
        }));
    }
    if receipts.is_empty() {
        return Ok(());
    }
    let receipts = Value::from(receipts);
    advance_revision(tx, &receipts).await?;
    let context = rules.context();
    sqlx::query(
        "INSERT INTO game_character_xp_receipts( \
           reward_occurrence_id, command_binding, policy_digest, character_id, \
           original_character_revision, committed_character_revision, \
           level_before, level_after, experience_before, experience_after, experience_awarded, \
           profile_revision, ruleset_revision, content_revision, simulation_revision, \
           evidence_revision, declaration_revision, policy_revision, reward_revision, committed_at) \
         SELECT x.g, x.b, $2, x.c, x.v0, x.v1, x.l0, x.l1, x.e0, x.e1, x.e1 - x.e0, \
                $3, $4, $5, $6, $7, $8, $9, $10, \
                floor(extract(epoch FROM statement_timestamp())*1000)::bigint \
           FROM jsonb_to_recordset($1) AS x(c uuid, v0 numeric, v1 numeric, g uuid, b bytea, \
                l0 bigint, l1 bigint, e0 bigint, e1 bigint)",
    )
    .bind(&receipts)
    .bind(policy.as_slice())
    .bind(&context.profile)
    .bind(&context.ruleset)
    .bind(&context.content)
    .bind(&context.simulation)
    .bind(&context.evidence)
    .bind(&context.declaration)
    .bind(rules.policy_revision())
    .bind(rules.reward_revision())
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_xp_receipt_rewards( \
           reward_occurrence_id, group_occurrence_id, character_id, amount) \
         SELECT x.o, x.g, x.c, x.a \
           FROM jsonb_to_recordset($1) AS x(o uuid, g uuid, c uuid, a bigint)",
    )
    .bind(Value::from(rewards))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The receipt names what it covers: the Character, the policy and every reward in order.
fn group_binding(character: CharacterId, group: &ExperienceGroup, policy: &[u8; 32]) -> Vec<u8> {
    let mut hash = Sha256::new()
        .chain_update(b"oteryn/channel-save/experience/v1")
        .chain_update(group.occurrence.as_bytes())
        .chain_update(character.as_bytes())
        .chain_update(group.before.total.to_be_bytes())
        .chain_update(policy);
    for (occurrence, amount) in &group.rewards {
        hash.update(occurrence.as_bytes());
        hash.update(amount.to_be_bytes());
    }
    let mut binding = vec![1];
    binding.extend_from_slice(&hash.finalize());
    binding
}

const FAMILIES: [(&str, &str); 16] = [
    ("magic_level", "::integer"),
    ("mana_spent", ""),
    ("fist_level", "::integer"),
    ("fist_tries", ""),
    ("club_level", "::integer"),
    ("club_tries", ""),
    ("sword_level", "::integer"),
    ("sword_tries", ""),
    ("axe_level", "::integer"),
    ("axe_tries", ""),
    ("distance_level", "::integer"),
    ("distance_tries", ""),
    ("shielding_level", "::integer"),
    ("shielding_tries", ""),
    ("fishing_level", "::integer"),
    ("fishing_tries", ""),
];

/// The family columns with a suffix, comma separated.
fn family_columns(prefix: &str, suffix: &str) -> String {
    FAMILIES
        .map(|(column, _)| format!("{prefix}{column}{suffix}"))
        .join(", ")
}

/// The elements of a `bigint[]` in family order, with the type of their column.
fn family_elements(array: &str) -> String {
    let mut index = 0;
    FAMILIES
        .map(|(_, cast)| {
            index += 1;
            format!("{array}[{index}]{cast}")
        })
        .join(", ")
}

async fn write_training(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    roots: &mut BTreeMap<CharacterId, Root>,
    stop: &Stop,
) -> Written<()> {
    let changes: BTreeMap<CharacterId, &TrainingChange> = batch
        .characters
        .iter()
        .filter_map(|save| Some((save.session.character, save.training.as_ref()?)))
        .collect();
    if changes.is_empty() {
        return Ok(());
    }
    let stored = sqlx::query(concat!(
        "SELECT b.character_id::text AS character_id, b.vocation, b.magic_level, b.mana_spent, \
                b.fist_level, b.fist_tries, b.club_level, b.club_tries, b.sword_level, \
                b.sword_tries, b.axe_level, b.axe_tries, b.distance_level, b.distance_tries, \
                b.shielding_level, b.shielding_tries, b.fishing_level, b.fishing_tries, \
                b.stamina_minutes, b.offline_pool_s, b.offline_skill, ",
        durable_build_binding_column!(),
        " FROM game_character_build_state b WHERE b.character_id = ANY($1::text[]::uuid[]) \
          ORDER BY b.character_id FOR UPDATE OF b"
    ))
    .bind(ids(changes.keys().copied()))
    .fetch_all(&mut **tx)
    .await?;
    let mut builds = BTreeMap::new();
    for row in &stored {
        builds.insert(
            row_character(row)?,
            (
                DurableBuildState::stored_with_mana_policy(row)?,
                OfflineTrainingState::decode(row)?,
            ),
        );
    }
    let (mut rows, mut different) = (Vec::with_capacity(changes.len()), Vec::new());
    for (character, change) in &changes {
        // A Character without a row has the seed values, as in the single writer.
        let (build, offline) = builds.remove(character).unwrap_or_default();
        if build != change.before || offline.stamina_minutes != change.stamina.0 {
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &training_differs(&build, offline.stamina_minutes, change),
            );
            different.push(*character);
            continue;
        }
        let (before, after) = step(roots, *character)?;
        rows.push(json!({
            "c": uuid(character.as_bytes()),
            "v0": before.to_string(),
            "v1": after.to_string(),
            "o": uuid(change.occurrence.as_bytes()),
            "b": bytea(&training_binding(*character, change)),
            "d": bytea(&change.formula_digest),
            "voc": change.after.vocation(),
            "f0": change.before.family_values(),
            "f1": change.after.family_values(),
            "s0": change.stamina.0,
            "s1": change.stamina.1,
            "pool": offline.pool_seconds,
            "skill": offline.skill_code()?,
        }));
    }
    stop.none_refused(different, SaveRefusalReason::ValuesChanged)?;
    let rows = Value::from(rows);
    advance_revision(tx, &rows).await?;
    let receipts = format!(
        "INSERT INTO game_character_build_receipts( \
           build_occurrence_id, command_binding, policy_digest, character_id, \
           original_character_revision, committed_character_revision, cause, \
           level_before, level_after, experience_before, experience_after, \
           vocation_before, {before_columns}, vocation_after, {after_columns}, \
           stance_before, stance_after, profile_revision, ruleset_revision, content_revision, \
           simulation_revision, evidence_revision, declaration_revision, policy_revision, \
           reward_revision, committed_at, stamina_minutes_before, stamina_minutes_after, \
           offline_pool_s_before, offline_pool_s_after, offline_skill_before, offline_skill_after) \
         SELECT x.o, x.b, x.d, x.c, x.v0, x.v1, 'training', s.level, s.level, \
                s.total_experience, s.total_experience, x.voc, {before}, x.voc, {after}, \
                NULL, NULL, s.profile_revision, s.ruleset_revision, s.content_revision, \
                s.simulation_revision, s.evidence_revision, s.declaration_revision, \
                s.policy_revision, s.reward_revision, \
                floor(extract(epoch FROM statement_timestamp())*1000)::bigint, \
                x.s0, x.s1, x.pool, x.pool, x.skill, x.skill \
           FROM jsonb_to_recordset($1) AS x(c uuid, v0 numeric, v1 numeric, o uuid, b bytea, \
                d bytea, voc text, f0 bigint[], f1 bigint[], s0 integer, s1 integer, \
                pool integer, skill smallint) \
           JOIN game_character_progression_state s ON s.character_id = x.c",
        before_columns = family_columns("", "_before"),
        after_columns = family_columns("", "_after"),
        before = family_elements("x.f0"),
        after = family_elements("x.f1"),
    );
    let states = format!(
        "INSERT INTO game_character_build_state(character_id, vocation, {columns}, \
           committed_character_revision, last_build_occurrence_id, offline_pool_s, offline_skill) \
         SELECT x.c, x.voc, {after}, x.v1, x.o, x.pool, x.skill \
           FROM jsonb_to_recordset($1) AS x(c uuid, v1 numeric, o uuid, voc text, f1 bigint[], \
                pool integer, skill smallint) \
         ON CONFLICT (character_id) DO UPDATE SET (vocation, {columns}, \
           committed_character_revision, last_build_occurrence_id, offline_pool_s, offline_skill) \
         = (EXCLUDED.vocation, {excluded}, EXCLUDED.committed_character_revision, \
            EXCLUDED.last_build_occurrence_id, EXCLUDED.offline_pool_s, EXCLUDED.offline_skill)",
        columns = family_columns("", ""),
        after = family_elements("x.f1"),
        excluded = family_columns("EXCLUDED.", ""),
    );
    for statement in [receipts, states] {
        // Only fixed column names are formatted in; every value is in the bound JSON.
        let written = sqlx::query(sqlx::AssertSqlSafe(statement))
            .bind(&rows)
            .execute(&mut **tx)
            .await?;
        if usize::try_from(written.rows_affected()).ok() != Some(changes.len()) {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    // The runtime role may not write stamina; this function proves it with the receipt above.
    sqlx::query(
        "SELECT game_hunting_set_stamina(x.c, x.o, x.s1) \
           FROM jsonb_to_recordset($1) AS x(c uuid, o uuid, s0 integer, s1 integer) \
          WHERE x.s1 < x.s0",
    )
    .bind(&rows)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Which stored values are not the ones that the live state went on from, as `stored/live`. The
/// player of such an entry has to leave, so the line has to name the cause.
fn training_differs(
    build: &DurableBuildState,
    stamina: u16,
    change: &TrainingChange,
) -> oteryn_error_codes::Line<'static> {
    let live = &change.before;
    let mut values = Vec::new();
    if build.vocation() != live.vocation() {
        values.push(format!("vocation:{}/{}", build.vocation(), live.vocation()));
    }
    if build.magic() != live.magic() {
        values.push(format!("magic:{:?}/{:?}", build.magic(), live.magic()));
    }
    if build.legacy_mana() != live.legacy_mana() {
        values.push(format!(
            "mana_encoding:{}/{}",
            build.legacy_mana(),
            live.legacy_mana()
        ));
    }
    for (family, (stored, live)) in build.skills().iter().zip(live.skills()).enumerate() {
        if *stored != live {
            values.push(format!("skill_{family}:{stored:?}/{live:?}"));
        }
    }
    if stamina != change.stamina.0 {
        values.push(format!("stamina:{stamina}/{}", change.stamina.0));
    }
    oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Warn,
        "durability",
        "training_save_differs",
    )
    .field(
        "values",
        oteryn_error_codes::FieldValue::Owned(values.join(",")),
    )
}

/// Version 3 of the build binding: two flags for the encoding of the mana progress, then the
/// ordinary versioned digest. The readers of the build row take the flags from here.
fn training_binding(character: CharacterId, change: &TrainingChange) -> Vec<u8> {
    let mut hash = Sha256::new()
        .chain_update(b"oteryn/channel-save/training/v1")
        .chain_update(change.occurrence.as_bytes())
        .chain_update(character.as_bytes())
        .chain_update(change.formula_digest)
        .chain_update(change.after.vocation().as_bytes());
    for value in change
        .before
        .family_values()
        .into_iter()
        .chain(change.after.family_values())
    {
        hash.update(value.to_be_bytes());
    }
    hash.update(change.stamina.0.to_be_bytes());
    hash.update(change.stamina.1.to_be_bytes());
    let mut binding = vec![
        3,
        u8::from(change.before.legacy_mana()) | (u8::from(change.after.legacy_mana()) << 1),
        1,
    ];
    binding.extend_from_slice(&hash.finalize());
    binding
}

/// The kills with their members. A death key is unique, so no kill is ever paid twice.
async fn write_kills(tx: &mut Transaction<'_, Postgres>, kills: &[KillFacts]) -> Written<()> {
    if kills.is_empty() {
        return Ok(());
    }
    let party = |party: Option<([u8; 16], u64)>| {
        (
            party.map(|(id, _)| uuid(&id)),
            party.map(|(_, revision)| revision.to_string()),
        )
    };
    let (mut deaths, mut members) = (Vec::with_capacity(kills.len()), Vec::new());
    for kill in kills {
        let death = bytea(&kill.death_key);
        let (id, revision) = party(kill.party);
        deaths.push(json!({
            "k": death, "p": uuid(kill.principal.as_bytes()), "n": kill.creature,
            "x": kill.base_xp, "ms": kill.death_at_us / 1_000,
            "us": kill.death_at_us.to_string(), "m": kill.members.len(), "s": kill.shared,
            "pi": id, "pr": revision,
        }));
        for member in &kill.members {
            let (id, revision) = party(member.party);
            let hunt = member.modifiers;
            members.push(json!({
                "k": death, "c": uuid(member.session.character.as_bytes()),
                "o": member.reward.map(|(occurrence, _)| uuid(occurrence.as_bytes())),
                "a": member.reward.map_or(0, |(_, amount)| amount),
                "s": member.shared, "pi": id, "pr": revision, "r": member.raw_share,
                "ps": hunt.prey_slot, "pe": hunt.prey_epoch, "pg": hunt.prey_grade,
                "pp": hunt.prey_percent, "st": hunt.stamina_minutes, "bo": hunt.xp_boost_percent,
            }));
        }
    }
    sqlx::query(
        "INSERT INTO game_party_kill_xp_receipts(death_key, principal_id, creature_key, base_xp, \
           death_at_ms, death_at_us, principal_count, shared, party_id, party_revision) \
         SELECT x.k, x.p, x.n, x.x, x.ms, x.us, x.m, x.s, x.pi, x.pr \
           FROM jsonb_to_recordset($1) AS x(k bytea, p uuid, n text, x bigint, ms bigint, \
                us numeric, m smallint, s boolean, pi uuid, pr numeric)",
    )
    .bind(Value::from(deaths))
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_party_kill_xp_members(death_key, character_id, grouped_reward_id, \
           shared, party_id, party_revision, raw_share, prey_slot, prey_epoch, prey_grade, \
           prey_percent, stamina_minutes, xp_awarded, xp_boost_percent) \
         SELECT x.k, x.c, x.o, x.s, x.pi, x.pr, x.r, x.ps, x.pe, x.pg, x.pp, x.st, x.a, x.bo \
           FROM jsonb_to_recordset($1) AS x(k bytea, c uuid, o uuid, a bigint, s boolean, \
                pi uuid, pr numeric, r bigint, ps smallint, pe bigint, pg smallint, \
                pp smallint, st integer, bo smallint)",
    )
    .bind(Value::from(members))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The last position of each Character. A pending respawn or arrival owns the placement, and a
/// newer position that was written at once stays.
async fn write_positions(tx: &mut Transaction<'_, Postgres>, batch: &ChannelBatch) -> Written<()> {
    let rows: Vec<Value> = batch
        .characters
        .iter()
        .filter_map(|save| {
            let position = save.position.as_ref()?;
            let record = &position.record;
            Some(json!({
                "c": uuid(save.session.character.as_bytes()),
                "w": uuid(record.world_id.as_bytes()),
                "x": record.cell.x, "y": record.cell.y, "z": record.cell.floor,
                "fd": bytea(&record.coordinate_frame_digest),
                "md": bytea(&record.map_revision_digest),
                "ad": bytea(&record.server_artifact_digest),
                "l": save.session.lease_generation.to_string(),
                "q": position.write_sequence.to_string(),
                "hp": record.vitals.map(|vitals| vitals.health()),
                "mp": record.vitals.map(|vitals| vitals.mana()),
                "rest": record.rest,
            }))
        })
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO game_character_last_positions AS p \
            (character_id, world_id, tile_x, tile_y, tile_floor, coordinate_frame_digest, \
             map_revision_digest, server_artifact_digest, character_lease_generation, \
             write_sequence, health, mana, rest) \
         SELECT v.c, v.w, v.x, v.y, v.z, v.fd, v.md, v.ad, v.l, v.q, v.hp, v.mp, v.rest \
           FROM jsonb_to_recordset($1) AS v(c uuid, w uuid, x integer, y integer, z smallint, \
                fd bytea, md bytea, ad bytea, l numeric, q numeric, hp integer, mp integer, \
                rest integer[]) \
          WHERE NOT EXISTS (SELECT 1 FROM game_character_pending_respawns r \
                             WHERE r.character_id = v.c) \
            AND NOT EXISTS (SELECT 1 FROM game_character_pending_arrivals a \
                             WHERE a.character_id = v.c) \
         ON CONFLICT (character_id) DO UPDATE SET \
             world_id = EXCLUDED.world_id, tile_x = EXCLUDED.tile_x, tile_y = EXCLUDED.tile_y, \
             tile_floor = EXCLUDED.tile_floor, \
             coordinate_frame_digest = EXCLUDED.coordinate_frame_digest, \
             map_revision_digest = EXCLUDED.map_revision_digest, \
             server_artifact_digest = EXCLUDED.server_artifact_digest, \
             character_lease_generation = EXCLUDED.character_lease_generation, \
             write_sequence = EXCLUDED.write_sequence, health = EXCLUDED.health, \
             mana = EXCLUDED.mana, rest = EXCLUDED.rest, house_key = NULL, \
             origin_channel_id = NULL, origin_tile_x = NULL, origin_tile_y = NULL, \
             origin_tile_floor = NULL \
         WHERE (p.character_lease_generation, p.write_sequence) \
             < (EXCLUDED.character_lease_generation, EXCLUDED.write_sequence)",
    )
    .bind(Value::from(rows))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The condition snapshot of each Character. What is left of the logout block and of the spell
/// cooldowns is counted at the moment it was taken, and `saved_at` is that moment, so a save that
/// waited neither lengthens them nor hides a newer one. A snapshot saved at once after this one was
/// taken stays, and a death that came between them has ended them all.
async fn write_conditions(tx: &mut Transaction<'_, Postgres>, batch: &ChannelBatch) -> Written<()> {
    let now = Instant::now();
    let mut rows = Vec::new();
    for save in &batch.characters {
        if let Some(conditions) = &save.conditions {
            rows.push(json!({
                "c": uuid(save.session.character.as_bytes()),
                "l": save.session.lease_generation.to_string(),
                "d": bytea(&conditions.snapshot.content_digest),
                "s": condition_json(conditions, conditions.taken_at),
                "age": micros(now, conditions.taken_at),
            }));
        }
    }
    if rows.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO game_character_condition_snapshots AS t \
            (character_id, character_lease_generation, content_digest, snapshot, saved_at) \
         SELECT x.c, x.l, x.d, x.s, clock_timestamp() - x.age * interval '1 microsecond' \
           FROM jsonb_to_recordset($1) AS x(c uuid, l numeric, d bytea, s jsonb, age bigint) \
          WHERE NOT EXISTS (SELECT 1 FROM game_character_pending_respawns r \
                             WHERE r.character_id = x.c) \
         ON CONFLICT (character_id) DO UPDATE SET \
             character_lease_generation = EXCLUDED.character_lease_generation, \
             content_digest = EXCLUDED.content_digest, snapshot = EXCLUDED.snapshot, \
             saved_at = EXCLUDED.saved_at \
         WHERE t.character_lease_generation < EXCLUDED.character_lease_generation \
            OR (t.character_lease_generation = EXCLUDED.character_lease_generation \
                AND t.saved_at <= EXCLUDED.saved_at)",
    )
    .bind(Value::from(rows))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The microseconds from `earlier` to `later`, 0 when they are the other way round.
fn micros(later: Instant, earlier: Instant) -> i64 {
    i64::try_from(later.saturating_duration_since(earlier).as_micros()).unwrap_or(i64::MAX)
}

/// The same document that the logout writer stores.
fn condition_json(value: &ConditionValue, now: Instant) -> Value {
    let mut document = value.snapshot.conditions.clone();
    let Some(fields) = document.as_object_mut() else {
        return document;
    };
    let remaining = value
        .snapshot
        .pve_logout_deadline
        .map_or(0, |deadline| micros(deadline, now));
    if remaining > 0 {
        fields.insert("pve_logout_remaining_us".to_owned(), remaining.into());
    }
    let cooldowns: Vec<(&str, i64)> = value
        .snapshot
        .spell_cooldowns
        .iter()
        .map(|(key, deadline)| (key.as_str(), micros(*deadline, now)))
        .filter(|(_, left)| *left > 0)
        .collect();
    if !cooldowns.is_empty() {
        fields.insert("spell_cooldowns_remaining_us".to_owned(), json!(cooldowns));
    }
    document
}

/// The revisions of the training receipts of this save and the races it completed, read back from
/// the rows it wrote.
pub(super) async fn saved_training(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
) -> Written<SavedBatch> {
    let changes: BTreeMap<CharacterId, &TrainingChange> = batch
        .characters
        .iter()
        .filter_map(|save| Some((save.session.character, save.training.as_ref()?)))
        .collect();
    let completed = completed_races(tx, batch).await?;
    if changes.is_empty() {
        return Ok(SavedBatch {
            completed,
            ..SavedBatch::default()
        });
    }
    let rows = sqlx::query(
        "SELECT character_id::text AS character_id, \
                original_character_revision::text AS original, \
                committed_character_revision::text AS committed \
           FROM game_character_build_receipts \
          WHERE build_occurrence_id = ANY($1::text[]::uuid[])",
    )
    .bind(
        changes
            .values()
            .map(|change| uuid(change.occurrence.as_bytes()))
            .collect::<Vec<_>>(),
    )
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() != changes.len() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let revision = |row: &PgRow, column: &str| {
        CharacterRevision::new(numeric_u64(row, column)?)
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let mut training = Vec::with_capacity(rows.len());
    for row in &rows {
        let character = row_character(row)?;
        training.push(SavedTraining {
            character,
            occurrence: changes
                .get(&character)
                .ok_or(DurabilityError::InvalidStoredState)?
                .occurrence,
            original_revision: revision(row, "original")?,
            committed_revision: revision(row, "committed")?,
        });
    }
    Ok(SavedBatch {
        training,
        completed,
        ..SavedBatch::default()
    })
}
