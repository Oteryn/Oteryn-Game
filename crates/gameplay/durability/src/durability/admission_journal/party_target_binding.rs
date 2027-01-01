//! Visibility input for a party consent operation, issued from the actual current journal
//! and held physical owner. It grants no invitation or membership by itself.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::{ACTIVE, active_committed_binding_is_valid, load_session_for_update};
use crate::durability::{
    DurabilityError, DurabilityRoot,
    fresh_admission::FreshAdmissionStore,
    spell_item_transaction::{
        SpellItemAuthority, SpellItemScopeAuthority, check_scope_transaction, check_transaction,
    },
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState, MovementPositionSnapshot,
    RuntimeScopeRefV1,
};
use sqlx::{Postgres, Row, Transaction};
#[derive(Debug)]
pub struct QualifiedPartyVisibleTarget<'owner> {
    runtime: &'owner ChannelRuntimeV1,
    caster: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    target_position: MovementPositionSnapshot,
    character: [u8; 16],
    scope: RuntimeScopeRefV1,
    scope_generation: u64,
}
impl QualifiedPartyVisibleTarget<'_> {
    pub fn character(&self) -> [u8; 16] {
        self.character
    }
    pub fn matches(&self, authority: &SpellItemAuthority) -> bool {
        let actual = self.runtime.binding();
        authority.runtime_scope() == actual.runtime_scope()
            && authority.scope_generation() == self.scope_generation
            && self.scope == actual.runtime_scope()
            && self
                .runtime
                .player_control_facts(self.caster, authority.game_session_id())
                .is_ok_and(|p| p.control_loss.is_none())
            && self
                .runtime
                .player_control_facts(self.target, self.session)
                .is_ok_and(|p| p.control_loss.is_none())
            && self.runtime.read_actor_position(self.target) == Ok(self.target_position)
    }
}
pub async fn prove_visible_party_target_in_transaction<'owner>(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &'owner ChannelRuntimeV1,
    caster: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
) -> Result<Option<QualifiedPartyVisibleTarget<'owner>>, DurabilityError> {
    check_transaction(tx, authority)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    let binding = runtime.binding();
    if caster == target
        || runtime.owner_fence().is_err()
        || authority.runtime_scope() != binding.runtime_scope()
        || authority.scope_generation() != binding.scope_generation().get()
        || !runtime
            .player_control_facts(caster, authority.game_session_id())
            .is_ok_and(|p| p.control_loss.is_none())
        || !runtime
            .player_control_facts(target, session)
            .is_ok_and(|p| p.control_loss.is_none())
    {
        return Ok(None);
    }
    let caster_position = runtime
        .read_actor_position(caster)
        .map_err(|_| DurabilityError::Unavailable)?;
    let target_position = runtime
        .read_actor_position(target)
        .map_err(|_| DurabilityError::Unavailable)?;
    let c = caster_position.position();
    let t = target_position.position();
    let dx = i64::from(t.x) - i64::from(c.x);
    let dy = i64::from(t.y) - i64::from(c.y);
    if c.floor != t.floor || !(-8..=9).contains(&dx) || !(-6..=7).contains(&dy) {
        return Ok(None);
    }
    let Some(row) = load_session_for_update(tx, session.as_bytes()).await? else {
        return Ok(None);
    };
    if row.try_get::<i16, _>("session_state")? != ACTIVE
        || row.try_get::<Vec<u8>, _>("world_id")? != binding.world_id().as_bytes()
        || row.try_get::<Vec<u8>, _>("runtime_scope_world_id")? != binding.world_id().as_bytes()
        || !row_matches_scope(&row, binding.runtime_scope())?
        || row.try_get::<String, _>("scope_ownership_generation")?
            != binding.scope_generation().get().to_string()
        || !canonical_current_party_session(tx, root, session, &row, authority.runtime_scope())
            .await?
    {
        return Ok(None);
    }
    let character: [u8; 16] = row
        .try_get::<Vec<u8>, _>("character_id")?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(Some(QualifiedPartyVisibleTarget {
        runtime,
        caster,
        target,
        session,
        target_position,
        character,
        scope: binding.runtime_scope(),
        scope_generation: binding.scope_generation().get(),
    }))
}

/// Same current journal owner, without a viewport filter: source party/Serene consumers
/// decide visibility from the actual position afterward. No name/character guess is accepted.
pub async fn current_colocated_party_character_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Result<Option<[u8; 16]>, DurabilityError> {
    let binding = runtime.binding();
    if runtime.owner_fence().is_err()
        || authority.runtime_scope() != binding.runtime_scope()
        || authority.scope_generation() != binding.scope_generation().get()
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|p| p.control_loss.is_none())
    {
        return Ok(None);
    }
    if let Some(character) = authority.kept_party_character(actor, session) {
        return Ok(Some(character));
    }
    check_transaction(tx, authority)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    let Some(row) = load_session_for_update(tx, session.as_bytes()).await? else {
        return Ok(None);
    };
    if row.try_get::<i16, _>("session_state")? != ACTIVE
        || row.try_get::<Vec<u8>, _>("world_id")? != binding.world_id().as_bytes()
        || row.try_get::<Vec<u8>, _>("runtime_scope_world_id")? != binding.world_id().as_bytes()
        || !row_matches_scope(&row, binding.runtime_scope())?
        || row.try_get::<String, _>("scope_ownership_generation")?
            != binding.scope_generation().get().to_string()
        || !canonical_current_party_session(tx, root, session, &row, authority.runtime_scope())
            .await?
    {
        return Ok(None);
    }
    row.try_get::<Vec<u8>, _>("character_id")?
        .try_into()
        .map(Some)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

/// Physical presence sampled from the Channel owner before entering the World transaction.
pub struct CurrentPartyPresence {
    binding: oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding,
    actor: ExactActorRef,
    session: GameSessionId,
    control: oteryn_gameplay_entities::runtime_actor_carrier::PlayerControlFacts,
}

/// The session of a [`CurrentPartyPresence`] as sampled, for a look that outlives the borrow.
#[derive(Clone, Copy)]
pub(in crate::durability) struct SampledPartySession {
    binding: oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding,
    session: GameSessionId,
}

impl SampledPartySession {
    pub(in crate::durability) fn runtime_scope(&self) -> RuntimeScopeRefV1 {
        self.binding.runtime_scope()
    }

    pub(in crate::durability) fn scope_generation(
        &self,
    ) -> crate::foundation::ScopeOwnershipGeneration {
        self.binding.scope_generation()
    }

    /// The Character whose active session in this scope holds its lease and its account, or
    /// `None`. It locks nothing and does not replay the session's journal, so it shows a party
    /// and authorizes no write.
    pub(in crate::durability) async fn observe_current_character(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<Option<[u8; 16]>, DurabilityError> {
        let scope = self.runtime_scope();
        let character: Option<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid AND session_state=$2 AND world_id=encode($3,'hex')::uuid AND runtime_scope_world_id=encode($3,'hex')::uuid AND runtime_scope_channel_id IS NOT DISTINCT FROM encode($4,'hex')::uuid AND runtime_scope_instance_id IS NOT DISTINCT FROM encode($5,'hex')::uuid AND scope_ownership_generation=$6::text::numeric(20,0)")
            .bind(self.session.as_bytes().as_slice())
            .bind(ACTIVE)
            .bind(scope.world_id().as_bytes().as_slice())
            .bind(scope.channel_id().map(|channel| channel.as_bytes().to_vec()))
            .bind(scope.instance_id().map(|instance| instance.to_vec()))
            .bind(self.scope_generation().get().to_string())
            .fetch_optional(&mut **tx)
            .await?;
        let Some(character) = character else {
            return Ok(None);
        };
        if !session_claims_are_current(tx, self.session, scope).await? {
            return Ok(None);
        }
        character
            .try_into()
            .map(Some)
            .map_err(|_| DurabilityError::InvalidStoredState)
    }
}

impl CurrentPartyPresence {
    pub(in crate::durability) fn sampled(&self) -> SampledPartySession {
        SampledPartySession {
            binding: self.binding,
            session: self.session,
        }
    }

    pub fn qualify(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        let control = runtime.player_control_facts(actor, session).ok()?;
        control.control_loss.is_none().then_some(Self {
            binding: runtime.binding(),
            actor,
            session,
            control,
        })
    }

    pub(in crate::durability) fn actor_session(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.session)
    }

    pub fn binding(&self) -> oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding {
        self.binding
    }

    pub fn matches_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.binding() == self.binding
            && runtime.owner_fence().is_ok()
            && runtime.player_control_facts(self.actor, self.session) == Ok(self.control)
    }

    pub async fn current_character_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &DurabilityRoot,
        authority: &SpellItemScopeAuthority,
    ) -> Result<Option<[u8; 16]>, DurabilityError> {
        check_scope_transaction(tx, authority)
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        self.read_current_character_in_scope(
            tx,
            root,
            authority.runtime_scope(),
            authority.generation(),
        )
        .await
    }

    /// Read canonical presence for an already checked transaction and scope.
    pub(in crate::durability) async fn read_current_character_in_scope(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &DurabilityRoot,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<Option<[u8; 16]>, DurabilityError> {
        let Self {
            binding, session, ..
        } = *self;
        if scope != binding.runtime_scope() || generation != binding.scope_generation().get() {
            return Ok(None);
        }
        let Some(row) = load_session_for_update(tx, session.as_bytes()).await? else {
            return Ok(None);
        };
        if row.try_get::<i16, _>("session_state")? != ACTIVE
            || row.try_get::<Vec<u8>, _>("world_id")? != binding.world_id().as_bytes()
            || row.try_get::<Vec<u8>, _>("runtime_scope_world_id")? != binding.world_id().as_bytes()
            || !row_matches_scope(&row, binding.runtime_scope())?
            || row.try_get::<String, _>("scope_ownership_generation")?
                != binding.scope_generation().get().to_string()
            || !canonical_current_party_session(tx, root, session, &row, binding.runtime_scope())
                .await?
        {
            return Ok(None);
        }
        row.try_get::<Vec<u8>, _>("character_id")?
            .try_into()
            .map(Some)
            .map_err(|_| DurabilityError::InvalidStoredState)
    }
}

/// Commandless periodic source reader with a current scope and canonical actor/session.
pub async fn current_colocated_party_character_for_scope_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemScopeAuthority,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Result<Option<[u8; 16]>, DurabilityError> {
    let Some(presence) = CurrentPartyPresence::qualify(runtime, actor, session) else {
        return Ok(None);
    };
    presence
        .current_character_in_transaction(tx, root, authority)
        .await
}

/// Fresh entry has no committed reconnect attempt. Resolve its genuinely committed operation
/// through the existing bounded canonical reconciler, inside the same physical transaction.
/// An origin-present but absent/corrupt receipt must never fall back to a legacy record.
async fn canonical_current_party_session(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    session: GameSessionId,
    row: &sqlx::postgres::PgRow,
    scope: RuntimeScopeRefV1,
) -> Result<bool, DurabilityError> {
    canonical_current_source_session(tx, root, session, row, scope, false).await
}

/// Whether the account, the Character lease and the scope still name `session`.
async fn session_claims_are_current(
    tx: &mut Transaction<'_, Postgres>,
    session: GameSessionId,
    scope: RuntimeScopeRefV1,
) -> Result<bool, DurabilityError> {
    let mut key = crate::durability::runtime_scope_assignment::assignment_scope_key(scope);
    if matches!(scope, RuntimeScopeRefV1::Instance { .. }) {
        key[0] = 2;
    }
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s JOIN game_character_roots r USING(character_id) JOIN game_durability_admission_character_guards c USING(character_id) JOIN game_durability_admission_account_guards a ON a.account_id=c.account_id JOIN game_durability_admission_runtime_guards g ON g.scope_key=$2 WHERE s.game_session_id=encode($1,'hex')::uuid AND c.account_id=r.account_id AND c.world_id=r.world_id AND c.eligible AND c.lease_generation=s.character_lease_generation AND c.holder_game_session_id=s.game_session_id AND a.presence_character_id=s.character_id AND a.holder_game_session_id=s.game_session_id AND g.ready AND g.ownership_generation=s.scope_ownership_generation)")
        .bind(session.as_bytes().as_slice())
        .bind(key.as_slice())
        .fetch_one(&mut **tx)
        .await?)
}

// Read-only source callbacks also observe living avatars whose transport is in
// genuine canonical grace. This does not make them eligible to issue commands.
async fn canonical_current_source_session(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    session: GameSessionId,
    row: &sqlx::postgres::PgRow,
    scope: RuntimeScopeRefV1,
    allow_grace: bool,
) -> Result<bool, DurabilityError> {
    let fresh_origin: bool = sqlx::query_scalar("SELECT fresh_replay_key IS NOT NULL OR initial_fresh_replay_key IS NOT NULL FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(session.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    // The immutable receipt cannot supersede independently current account/Character claims.
    if !session_claims_are_current(tx, session, scope).await? {
        return Ok(false);
    }
    if !fresh_origin {
        // The legacy validator proves Active bindings only; never infer a
        // reconnectable journal origin from physical presence alone.
        return if row.try_get::<i16, _>("session_state")? == ACTIVE {
            active_committed_binding_is_valid(tx, session.as_bytes(), row).await
        } else {
            Ok(false)
        };
    }
    let store = FreshAdmissionStore::from_root(root.clone());
    let current = store.current_session_in_transaction(tx, session).await?;
    let activity_origin = store
        .committed_activity_origin_in_transaction(tx, current.commit().character_id(), session)
        .await?;
    if current.current_control_loss_epoch().is_some()
        && current.session_state() == GameSessionState::Active
    {
        // Same-session complete resume retains its full typed loss/budget/protection proof.
        // A genuine replaced current session uses the existing complete legacy validator.
        let resumed = current.current_game_session_id() == current.commit().game_session_id()
            && store.resumed_history_locked(tx, current).await?.is_some();
        if resumed {
            let predecessor = row
                .try_get::<Option<String>, _>("predecessor_generation")?
                .and_then(|value| value.parse::<u64>().ok());
            if predecessor.and_then(|value| value.checked_add(1))
                != Some(current.current_connection_generation().get())
            {
                return Ok(false);
            }
        } else if !active_committed_binding_is_valid(tx, session.as_bytes(), row).await? {
            return Ok(false);
        }
    } else if current.current_control_loss_epoch().is_none()
        && !activity_origin
        && (current.current_game_session_id() != current.commit().game_session_id()
            || current.current_connection_generation().get() != 1
            || current.current_transport() != Some(current.commit().initial_transport())
            || current.current_character_lease().generation()
                != current.commit().character_lease_generation())
    {
        return Ok(false);
    }
    if current.current_runtime_scope() != scope {
        return Ok(false);
    }
    let visible = current.session_state() == GameSessionState::Active
        || (allow_grace
            && current.session_state() == GameSessionState::Reconnectable
            && current.current_control_loss_epoch().is_some()
            && current.current_original_grace_deadline().is_some()
            && current.current_transport().is_none());
    Ok(visible
        && current.current_game_session_id() == session
        && row.try_get::<Vec<u8>, _>("character_id")? == current.commit().character_id().as_bytes()
        && row.try_get::<Vec<u8>, _>("world_id")? == current.commit().world_id().as_bytes()
        && row_matches_scope(row, scope)?
        && row.try_get::<String, _>("scope_ownership_generation")?
            == current.current_scope_generation().get().to_string()
        && row.try_get::<String, _>("character_lease_generation")?
            == current.current_character_lease().generation().to_string()
        && row.try_get::<String, _>("current_generation")?
            == current.current_connection_generation().get().to_string()
        && row.try_get::<Option<Vec<u8>>, _>("current_transport_ref")?
            == current.current_transport().map(|t| t.to_bytes().to_vec())
        && row.try_get::<Option<String>, _>("control_loss_epoch")?
            == current
                .current_control_loss_epoch()
                .map(|e| e.get().to_string())
        && row.try_get::<Option<i64>, _>("original_grace_deadline")?
            == current.current_original_grace_deadline())
}

/// Exact namespace, nullable identity and World comparison; two Instances never alias
/// because both lack a Channel identifier.
fn row_matches_scope(
    row: &sqlx::postgres::PgRow,
    scope: RuntimeScopeRefV1,
) -> Result<bool, DurabilityError> {
    let (kind, channel, instance) = match scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => {
            (1_i16, Some(*channel_id.as_bytes()), None)
        }
        RuntimeScopeRefV1::Instance { instance_id, .. } => (2_i16, None, Some(instance_id)),
    };
    Ok(row.try_get::<i16, _>("runtime_scope_kind")? == kind
        && row.try_get::<Vec<u8>, _>("runtime_scope_world_id")? == scope.world_id().as_bytes()
        && row.try_get::<Option<Vec<u8>>, _>("runtime_scope_channel_id")?
            == channel.map(|id| id.to_vec())
        && row.try_get::<Option<Vec<u8>>, _>("runtime_scope_instance_id")?
            == instance.map(|id| id.to_vec()))
}

/// Read the generation of the exact session already checked by the canonical observer factory.
/// Its share lock remains held until the caller finishes the presentation transaction.
pub async fn read_connection_generation_for_share_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    session: GameSessionId,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT current_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid FOR SHARE")
        .bind(session.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await
}

mod source_observation;
pub use source_observation::{
    CurrentPartyActorObservation, current_colocated_party_character_for_observation_in_transaction,
    observe_current_party_actor_for_source_read,
};

mod visible_observation;
pub use visible_observation::{
    CurrentVisibleActorObservation, current_visible_character_for_source_read_in_transaction,
    observe_current_visible_actor_for_source_read,
};
