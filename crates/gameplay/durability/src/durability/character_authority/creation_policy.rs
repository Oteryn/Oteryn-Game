//! The per-World rule that a new Character states its vocation at creation, or never does
//! (migration 5239, `docs/contracts/OTERYN_GAME_CHARACTER_VOCATIONLESS_CREATION_V1_PROPOSAL.md`).
use super::*;

/// More Worlds than one deployment serves; a longer list is an error, never a cut.
const MAX_WORLDS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocationAtCreation {
    /// Create version 2 and bootstrap version 4.
    Required,
    /// Create version 3 and bootstrap version 5; the player chooses in the game.
    Forbidden,
}

impl VocationAtCreation {
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Required => "REQUIRED",
            Self::Forbidden => "FORBIDDEN",
        }
    }

    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        [Self::Required, Self::Forbidden]
            .into_iter()
            .find(|value| value.token() == token)
    }

    /// Whether an intent that states a vocation, or does not, fits this World.
    #[must_use]
    pub const fn admits(self, states_vocation: bool) -> bool {
        matches!(self, Self::Required) == states_vocation
    }
}

/// One World's policy, as Game publishes it to Platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldCreationPolicy {
    pub world_id: WorldId,
    pub vocation_at_creation: VocationAtCreation,
    pub policy_revision: u64,
}

/// The policy that decides a creation, share-locked until the transaction ends. `None` is a
/// World without a row, which is a fault and never a default.
pub(in crate::durability) async fn lock_creation_policy(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: &[u8; 16],
) -> std::result::Result<Option<VocationAtCreation>, DurabilityError> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT game_world_creation_policy_lock(encode($1,'hex')::uuid)",
    )
    .bind(world.as_slice())
    .fetch_one(&mut **tx)
    .await?
    .map(|token| VocationAtCreation::parse(&token).ok_or(DurabilityError::InvalidStoredState))
    .transpose()
}

fn revision(text: &str) -> std::result::Result<u64, DurabilityError> {
    text.parse()
        .map_err(|_| DurabilityError::InvalidStoredState)
}

impl DurabilityRoot {
    /// Control role only: set one World's policy and return its revision. Refused for a World
    /// without a Channel assignment, and for `Forbidden` while new Characters do not start in
    /// Newhaven.
    pub async fn set_world_creation_policy(
        &self,
        world: WorldId,
        value: VocationAtCreation,
    ) -> Result<u64> {
        self.creation_policy_revision(
            "SELECT game_world_set_creation_policy(encode($1,'hex')::uuid,$2)::text",
            world,
            value.token().to_owned(),
        )
        .await
    }

    /// Move one World's revision past the one Platform holds, without changing the value.
    pub async fn raise_world_creation_policy(&self, world: WorldId, held: u64) -> Result<u64> {
        self.creation_policy_revision(
            "SELECT game_world_creation_policy_raise(encode($1,'hex')::uuid,$2::numeric)::text",
            world,
            held.to_string(),
        )
        .await
    }

    async fn creation_policy_revision(
        &self,
        query: &'static str,
        world: WorldId,
        argument: String,
    ) -> Result<u64> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let held: Option<String> = sqlx::query_scalar(query)
                        .bind(world.as_bytes().as_slice())
                        .bind(argument)
                        .fetch_one(&mut *tx)
                        .await?;
                    let Some(held) = held else {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    };
                    let held = revision(&held)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(held))
                })
            })
            .await?
    }

    /// Whether this Character still has to choose its vocation in the game, on a World where that
    /// is the only way to get one. Fresh admission asks before it reserves a runtime slot.
    pub async fn vocation_choice_pending(
        &self,
        character: [u8; 16],
        world: [u8; 16],
    ) -> std::result::Result<bool, DurabilityError> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    // An advisory read: a contended one yields the holder and admission retries.
                    crate::durability::db::bound_periodic_lock_wait(&mut tx).await?;
                    let forbidden: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_world_creation_policies WHERE world_id=encode($1,'hex')::uuid AND vocation_at_creation=$2)")
                        .bind(world.as_slice())
                        .bind(VocationAtCreation::Forbidden.token())
                        .fetch_one(&mut *tx)
                        .await?;
                    let pending = forbidden
                        && crate::durability::character_build::vocation_unchosen(
                            &mut tx,
                            &uuid_string(&character),
                        )
                        .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(pending)
                })
            })
            .await
    }

    /// Every World's current policy, in World order.
    pub async fn world_creation_policies(&self) -> Result<Vec<WorldCreationPolicy>> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let rows = sqlx::query("SELECT world_id::text AS world_id, vocation_at_creation, policy_revision::text AS policy_revision FROM game_world_creation_policies ORDER BY world_id LIMIT $1")
                        .bind(MAX_WORLDS as i64 + 1).fetch_all(&mut *tx).await?;
                    if rows.len() > MAX_WORLDS {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let policies = rows
                        .iter()
                        .map(|row| {
                            Ok(WorldCreationPolicy {
                                world_id: WorldId::from_bytes(uuid_text(row.try_get("world_id")?)?)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                                vocation_at_creation: VocationAtCreation::parse(
                                    row.try_get("vocation_at_creation")?,
                                )
                                .ok_or(DurabilityError::InvalidStoredState)?,
                                policy_revision: revision(row.try_get("policy_revision")?)?,
                            })
                        })
                        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(policies))
                })
            })
            .await?
    }
}
