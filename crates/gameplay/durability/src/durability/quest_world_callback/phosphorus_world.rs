//! A selected difficulty belongs to the exact native Phosphorus lever turn.
use crate::durability::{
    DurabilityError, character_progression::CurrentCharacterGameplayFence, quest_state::QuestCause,
    runtime_scope_assignment::assignment_scope_key,
};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use serde::Serialize;
use sqlx::Row;
use sqlx::{Postgres, Transaction};

use super::QuestWorldPartyMember;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/encounters/bosses/phosphorus-keys.json"),
    key: Key,
    auric_moon_sigil: Key,
    lever: Key,
);

pub const KEY: &str = PROFILE.key;
pub const FINAL_CREATURE: &str = oteryn_gameplay_entities::carrier::PHOSPHORUS_FINAL;
pub const AURIC_MOON_SIGIL: &str = PROFILE.auric_moon_sigil;
const MAX_MEMBERS: usize = 5;
const LEVER: &str = PROFILE.lever;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhosphorusSelection {
    pub context: [u8; 16],
    pub difficulty: u8,
    pub members: Vec<QuestWorldPartyMember>,
}

/// The existing W21 Start receipt is consumed under the same Character and World
/// locks as the authored lever. An ordinary USE supplies no selected difficulty.
pub(in crate::durability) async fn admit(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    cause: QuestCause,
    key: &str,
    input: &PhosphorusSelection,
) -> Result<bool, DurabilityError> {
    let QuestCause::Use(command) = cause else {
        return Ok(false);
    };
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    if key != LEVER
        || command.game_session_id() != fence.game_session_id
        || !(1..=28).contains(&input.difficulty)
        || input.context == [0; 16]
        || !(1..=MAX_MEMBERS).contains(&input.members.len())
        || !input.members.iter().any(|member| {
            member.character == *fence.character_id.as_bytes()
                && member.session == *fence.game_session_id.as_bytes()
                && member.lease_generation == fence.character_lease_generation
        })
    {
        return Ok(false);
    }
    let lease = fence.character_lease_generation.to_string();
    let generation = fence.scope_ownership_generation.get().to_string();
    let level = i16::from(input.difficulty);
    let selected: Option<i16> = sqlx::query_scalar(
        "SELECT selected_difficulty FROM game_boss_difficulty_contexts
          WHERE context_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid
            AND game_session_id=encode($3,'hex')::uuid AND connection_generation=$4::text::numeric
            AND character_lease_generation=$5::text::numeric AND scope_key=$6
            AND scope_ownership_generation=$7::text::numeric AND boss_key=$8
            AND start_command_id=$9::text::numeric AND progress_details AND NOT closed
            AND EXISTS (SELECT 1 FROM game_boss_room_catalogue catalogue
                        WHERE catalogue.boss_key=game_boss_difficulty_contexts.boss_key
                          AND catalogue.content_revision=game_boss_difficulty_contexts.content_revision
                          AND catalogue.enabled FOR SHARE)
          FOR UPDATE",
    )
    .bind(input.context.as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(fence.connection_generation.get().to_string())
    .bind(&lease)
    .bind(assignment_scope_key(fence.runtime_scope).as_slice())
    .bind(&generation)
    .bind(KEY)
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?;
    if selected != Some(level) {
        return Ok(false);
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    sqlx::query(
        "UPDATE game_phosphorus_world_attempts
        SET terminal_at=deadline
        WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
          AND scope_generation=$3::text::numeric AND terminal_at IS NULL AND deadline <= $4",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(&generation)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    let ready: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS(
            SELECT 1 FROM game_phosphorus_world_attempts a
            JOIN game_phosphorus_world_attempt_participants p USING (difficulty_context_id)
            WHERE p.character_id = ANY($1::uuid[]) AND a.opened_at > $2::bigint - 244800000
        )",
    )
    .bind(
        input
            .members
            .iter()
            .map(|member| sqlx::types::Uuid::from_bytes(member.character))
            .collect::<Vec<_>>(),
    )
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    if !ready {
        return Ok(false);
    }
    let inserted = sqlx::query("INSERT INTO game_phosphorus_world_attempts
        (difficulty_context_id,world_id,channel_id,scope_generation,difficulty,opened_at,deadline)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,$6+1200000)
        ON CONFLICT DO NOTHING")
        .bind(input.context.as_slice()).bind(world_id.as_bytes().as_slice())
        .bind(channel_id.as_bytes().as_slice()).bind(&generation).bind(level).bind(now)
        .execute(&mut **tx).await?.rows_affected();
    if inserted != 1 {
        return Ok(false);
    }
    for member in &input.members {
        let recorded = sqlx::query("INSERT INTO game_phosphorus_world_attempt_participants
            (difficulty_context_id,character_id,game_session_id,character_lease_generation)
            SELECT encode($1,'hex')::uuid,r.character_id,s.game_session_id,s.character_lease_generation
            FROM game_character_roots r JOIN game_durability_reconnect_sessions s USING(character_id)
            WHERE r.character_id=encode($2,'hex')::uuid AND r.world_id=encode($3,'hex')::uuid
              AND s.game_session_id=encode($4,'hex')::uuid AND s.character_lease_generation=$5::text::numeric
              AND s.current_generation=$6::text::numeric
              AND s.runtime_scope_kind=1 AND s.runtime_scope_world_id=encode($3,'hex')::uuid
              AND s.runtime_scope_channel_id=encode($7,'hex')::uuid
              AND s.session_state=2 AND s.current_transport_ref IS NOT NULL
              AND s.scope_ownership_generation=$8::text::numeric
            ON CONFLICT DO NOTHING")
            .bind(input.context.as_slice()).bind(member.character.as_slice()).bind(world_id.as_bytes().as_slice())
            .bind(member.session.as_slice()).bind(member.lease_generation.to_string())
            .bind(member.connection_generation.to_string()).bind(channel_id.as_bytes().as_slice())
            .bind(&generation).execute(&mut **tx).await?.rows_affected();
        if recorded != 1 || member.scope_generation != fence.scope_ownership_generation.get() {
            return Ok(false);
        }
    }
    sqlx::query("UPDATE game_boss_difficulty_contexts SET closed=true WHERE context_id=encode($1,'hex')::uuid")
        .bind(input.context.as_slice()).execute(&mut **tx).await?;
    Ok(true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::durability) enum Defeat {
    Victory,
    Expired,
}

/// Attribute a lethal final-form occurrence to its own selected attempt and captured roster.
pub(in crate::durability) async fn record_defeat(
    tx: &mut Transaction<'_, Postgres>,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    selection: ([u8; 16], u8),
    death: [u8; 16],
    at: i64,
) -> Result<Option<Defeat>, DurabilityError> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Ok(None);
    };
    let (context, difficulty) = selection;
    let row = sqlx::query(
        "SELECT deadline, uuid_send(death_id) AS death_id, victory
         FROM game_phosphorus_world_attempts
         WHERE difficulty_context_id=encode($1,'hex')::uuid
           AND world_id=encode($2,'hex')::uuid AND channel_id=encode($3,'hex')::uuid
           AND scope_generation=$4::text::numeric AND difficulty=$5
           AND $6 >= opened_at FOR UPDATE",
    )
    .bind(context.as_slice())
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(generation.get().to_string())
    .bind(i16::from(difficulty))
    .bind(at)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let previous: Option<Vec<u8>> = row.try_get("death_id")?;
    if let Some(previous) = previous {
        if previous.as_slice() != death {
            return Ok(None);
        }
        return Ok(Some(if row.try_get::<bool, _>("victory")? {
            Defeat::Victory
        } else {
            Defeat::Expired
        }));
    }
    let deadline: i64 = row.try_get("deadline")?;
    let victory = at <= deadline;
    sqlx::query(
        "UPDATE game_phosphorus_world_attempts
         SET terminal_at=$2,death_id=encode($3,'hex')::uuid,victory=$4
         WHERE difficulty_context_id=encode($1,'hex')::uuid",
    )
    .bind(context.as_slice())
    .bind(at.min(deadline))
    .bind(death.as_slice())
    .bind(victory)
    .execute(&mut **tx)
    .await?;
    if !victory {
        return Ok(Some(Defeat::Expired));
    }
    sqlx::query(
        "INSERT INTO game_character_boss_difficulty_records(character_id,boss_key,highest_defeated)
         SELECT character_id,$2,$3 FROM game_phosphorus_world_attempt_participants
         WHERE difficulty_context_id=encode($1,'hex')::uuid ORDER BY character_id
         ON CONFLICT(character_id,boss_key) DO UPDATE SET highest_defeated =
            greatest(game_character_boss_difficulty_records.highest_defeated,EXCLUDED.highest_defeated)",
    )
    .bind(context.as_slice())
    .bind(KEY)
    .bind(i16::from(difficulty))
    .execute(&mut **tx)
    .await?;
    Ok(Some(Defeat::Victory))
}

pub(in crate::durability) async fn defeated_difficulty(
    tx: &mut Transaction<'_, Postgres>,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    death: [u8; 16],
) -> Result<Option<i16>, DurabilityError> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar(
        "SELECT difficulty FROM game_phosphorus_world_attempts
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
           AND scope_generation=$3::text::numeric AND death_id=encode($4,'hex')::uuid AND victory",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(generation.get().to_string())
    .bind(death.as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}
