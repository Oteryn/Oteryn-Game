//! A public projection of current, independently validated World policies, never inferred types.
use super::admission_authority_guards::{AdmissionGuardStore, Reader, read_scope};
use super::highscore_snapshot::reply::HighscoresReply;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
};
use crate::foundation::{GameSessionId, GameSessionState, RuntimeScopeRefV1, WorldId};
use oteryn_protocol_oteryn::highscores::HighscoresQuery;
use oteryn_protocol_oteryn::highscores_catalogue::{
    self as wire, BattlEyeEntry, BattlEyeStatus, Entry, WorldType,
};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use sqlx::Row;
use std::collections::BTreeMap;
const SCOPES_SQL: &str = "SELECT scope_key FROM game_durability_admission_runtime_guards WHERE scope_key > $1 ORDER BY scope_key LIMIT 128";
const POLICY_SQL: &str = "SELECT world_type,battleye_status,source_pin,control_role,decision_identity FROM game_spell_field_world_policies WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision=$2";

impl DurabilityRoot {
    pub async fn read_highscores_world_catalogue(&self) -> Result<Vec<Entry>, DurabilityError> {
        Ok(self
            .read_world_catalogue(false)
            .await?
            .into_iter()
            .map(|row| row.entry)
            .collect())
    }

    async fn read_world_catalogue(
        &self,
        include_battleye: bool,
    ) -> Result<Vec<BattlEyeEntry>, DurabilityError> {
        let root = self.clone();
        self.issue_ready_semantic_pass()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_observation_transaction(holder, deadline).await?;
                    let store = AdmissionGuardStore::from_root(root.clone());
                    let mut worlds = BTreeMap::new();
                    let mut after: Vec<u8> = Vec::new();
                    loop {
                        let scopes = sqlx::query(SCOPES_SQL)
                            .bind(&after)
                            .fetch_all(&mut *tx)
                            .await?;
                        let Some(last) = scopes.last() else {
                            break;
                        };
                        after = last.try_get("scope_key")?;
                        for row in scopes {
                            let bytes: Vec<u8> = row.try_get("scope_key")?;
                            let mut reader = Reader::new(&bytes);
                            let scope = read_scope(&mut reader)?;
                            reader.finish()?;
                            let RuntimeScopeRefV1::Channel { world_id, .. } = scope else {
                                continue;
                            };
                            let guard = store
                                .load_locked(&mut tx, &AdmissionAuthorityGuardKeyV1::Runtime(scope))
                                .await?
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            let AdmissionAuthorityGuardStateV1::Runtime {
                                world_policy_revision,
                                ..
                            } = guard.state
                            else {
                                return Err(DurabilityError::InvalidStoredState);
                            };
                            // Catalogue metadata remains public while a World is offline.
                            // This type grants no live PvP authority.
                            let Some(policy) = sqlx::query(POLICY_SQL)
                                .bind(world_id.as_bytes().as_slice())
                                .bind(world_policy_revision)
                                .fetch_optional(&mut *tx)
                                .await?
                            else {
                                continue;
                            };
                            if policy.try_get::<String, _>("source_pin")?
                                != "99902524e052f37574194466c2949c576e4ab269"
                                || policy.try_get::<String, _>("control_role")?.is_empty()
                                || policy.try_get::<String, _>("decision_identity")?.is_empty()
                            {
                                return Err(DurabilityError::InvalidStoredState);
                            }
                            let kind = match policy.try_get::<i16, _>("world_type")? {
                                1 => WorldType::Optional,
                                2 => WorldType::Open,
                                3 => WorldType::Hardcore,
                                4 => WorldType::RetroOpen,
                                5 => WorldType::RetroHardcore,
                                _ => return Err(DurabilityError::InvalidStoredState),
                            };
                            let status = if include_battleye {
                                match policy.try_get::<Option<i16>, _>("battleye_status")? {
                                    None => BattlEyeStatus::Unknown,
                                    Some(id) => u8::try_from(id)
                                        .ok()
                                        .and_then(BattlEyeStatus::from_id)
                                        .ok_or(DurabilityError::InvalidStoredState)?,
                                }
                            } else {
                                BattlEyeStatus::Unknown
                            };
                            if worlds
                                .insert(*world_id.as_bytes(), (kind, status))
                                .is_some_and(|old| old != (kind, status))
                                || worlds.len() > wire::MAX_WORLDS
                            {
                                return Err(DurabilityError::InvalidStoredState);
                            }
                        }
                    }
                    let entries = worlds
                        .into_iter()
                        .map(|(world, (world_type, battleye))| {
                            Ok(BattlEyeEntry {
                                entry: Entry {
                                    world: wire::WorldId::decode(&world)
                                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                                    world_type,
                                },
                                battleye,
                            })
                        })
                        .collect::<Result<Vec<_>, DurabilityError>>()?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(entries)
                })
            })
            .await
    }
}
pub async fn answer_session(
    root: &DurabilityRoot,
    served_world: WorldId,
    world: WorldId,
    session: GameSessionId,
    query: Option<(HighscoresQuery, Option<WorldType>)>,
    include_battleye: bool,
) -> HighscoresReply {
    answer_session_inner(
        root,
        served_world,
        world,
        session,
        query,
        include_battleye,
        false,
    )
    .await
}

pub async fn answer_session_loyalty_v2(
    root: &DurabilityRoot,
    served_world: WorldId,
    world: WorldId,
    session: GameSessionId,
    query: HighscoresQuery,
    kind: Option<WorldType>,
) -> HighscoresReply {
    answer_session_inner(
        root,
        served_world,
        world,
        session,
        Some((query, kind)),
        false,
        true,
    )
    .await
}

async fn answer_session_inner(
    root: &DurabilityRoot,
    served_world: WorldId,
    world: WorldId,
    session: GameSessionId,
    query: Option<(HighscoresQuery, Option<WorldType>)>,
    include_battleye: bool,
    loyalty_v2: bool,
) -> HighscoresReply {
    use super::highscore_snapshot::reply::{answer_highscores, answer_loyalty_v2};
    if served_world != world {
        return HighscoresReply::Refused(RefusalDetail::AuthorityChanged);
    }
    let store = super::fresh_admission::FreshAdmissionStore::from_root(root.clone());
    let pass = match root.issue_ready_semantic_pass().await {
        Ok(pass) => pass,
        Err(error) => return read_refusal(error),
    };
    let current = match pass
        .run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = super::db::begin_observation_transaction(holder, deadline).await?;
                let current = match store.current_session_in_transaction(&mut tx, session).await {
                    Ok(current) => Some(current),
                    Err(DurabilityError::Unavailable) => None,
                    Err(error) => return Err(error),
                };
                super::db::commit_semantic_read(tx, deadline).await?;
                Ok(current)
            })
        })
        .await
    {
        Ok(Some(current)) => current,
        Ok(None) => return HighscoresReply::Refused(RefusalDetail::AuthorityChanged),
        Err(error) => return read_refusal(error),
    };
    if current.session_state() == GameSessionState::Terminal || current.commit().world_id() != world
    {
        return HighscoresReply::Refused(RefusalDetail::AuthorityChanged);
    }
    let unavailable = HighscoresReply::Refused(RefusalDetail::Unavailable);
    if include_battleye {
        return match root.read_world_catalogue(true).await {
            Ok(entries) => wire::encode_battleye_catalogue(&entries)
                .map_or(unavailable, HighscoresReply::Result),
            Err(error) => read_refusal(error),
        };
    }
    let Some((query, kind)) = query else {
        return match root.read_highscores_world_catalogue().await {
            Ok(entries) => {
                wire::encode_catalogue(&entries).map_or(unavailable, HighscoresReply::Result)
            }
            Err(error) => read_refusal(error),
        };
    };
    if let Some(kind) = kind {
        let entries = match root.read_highscores_world_catalogue().await {
            Ok(entries) => entries,
            Err(error) => return read_refusal(error),
        };
        let target = query.world.unwrap_or(world);
        if !entries
            .iter()
            .any(|entry| entry.world.as_bytes() == target.as_bytes() && entry.world_type == kind)
        {
            return HighscoresReply::Refused(RefusalDetail::InvalidRequest);
        }
    }
    if loyalty_v2 {
        answer_loyalty_v2(root, world, session, query).await
    } else {
        answer_highscores(root, world, current.commit().character_id(), query).await
    }
}

fn read_refusal(error: DurabilityError) -> HighscoresReply {
    HighscoresReply::Refused(if error.is_holder_unavailable() {
        RefusalDetail::Busy
    } else {
        RefusalDetail::Unavailable
    })
}
