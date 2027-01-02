//! Core part of `gameplay_transport::activity_runtime`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod lineage;
pub mod source_bundle;

use super::channel_states::ChannelSessionStates;
use super::connection::AdmittedSession;
use crate::content::NativeEntryMovementCells;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;
use lineage::ActivityConnectionLineage;
use lineage::advance_lineage;
use lineage::current_connection;
use lineage::prune_delivered_lineage;
use lineage::same_connection;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::Mutex;

/// Existing borrowed boot owners and independently owned activity runtimes use
/// the same lock API. Cloning the handle never clones a playable actor payload.
pub enum SharedOwner<'a, T> {
    Borrowed(&'a T),
    Owned(Arc<T>),
}

impl<T> Clone for SharedOwner<'_, T> {
    fn clone(&self) -> Self {
        match self {
            Self::Borrowed(value) => Self::Borrowed(value),
            Self::Owned(value) => Self::Owned(Arc::clone(value)),
        }
    }
}

impl<T> Deref for SharedOwner<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Borrowed(value) => value,
            Self::Owned(value) => value,
        }
    }
}

impl<'a, T> From<&'a T> for SharedOwner<'a, T> {
    fn from(value: &'a T) -> Self {
        Self::Borrowed(value)
    }
}

impl<T> From<Arc<T>> for SharedOwner<'_, T> {
    fn from(value: Arc<T>) -> Self {
        Self::Owned(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeKey {
    pub tag: u8,
    pub world: [u8; 16],
    pub identity: [u8; 16],
    pub generation: u64,
}

impl ScopeKey {
    pub fn new(scope: RuntimeScopeRefV1, generation: u64) -> Self {
        let (tag, identity) = match scope {
            RuntimeScopeRefV1::Channel { channel_id, .. } => (1, *channel_id.as_bytes()),
            RuntimeScopeRefV1::Instance { instance_id, .. } => (2, instance_id),
        };
        Self {
            tag,
            world: *scope.world_id().as_bytes(),
            identity,
            generation,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityTemplateKey {
    pub key: String,
    pub revision: String,
}

/// Channel assets borrow the real activation owner. Instance assets own their
/// qualified room and fresh scoped bundle map through handoff and recovery.
#[derive(Clone)]
pub struct ActivityRuntimeAssets<'a> {
    pub movement_cells: SharedOwner<'a, NativeEntryMovementCells>,
    pub rooms: super::SeamRooms<'a>,
}

impl ActivityRuntimeAssets<'_> {
    pub fn movement_cells(&self) -> &NativeEntryMovementCells {
        &self.movement_cells
    }
    pub fn rooms(&self) -> &super::SeamRooms<'_> {
        &self.rooms
    }
}

/// The proposed runtime could not be registered under the current allocation,
/// node, content and capability proofs. No runtime was published on this error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityRuntimeRegistrationError {
    /// The database stayed busy for the whole command; nothing was registered.
    Busy,
    ContentUnavailable,
    AuthorityRejected,
}

impl std::fmt::Display for ActivityRuntimeRegistrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("activity runtime registration was refused")
    }
}

impl std::error::Error for ActivityRuntimeRegistrationError {}

impl From<ActivityRuntimeRegistrationError>
    for crate::durability::activity_handoff::ActivityRefusal
{
    fn from(error: ActivityRuntimeRegistrationError) -> Self {
        match error {
            ActivityRuntimeRegistrationError::Busy => Self::Busy,
            ActivityRuntimeRegistrationError::ContentUnavailable => Self::ContentUnavailable,
            ActivityRuntimeRegistrationError::AuthorityRejected => Self::AuthorityRejected,
        }
    }
}

#[derive(Clone)]
pub struct RegisteredRuntime<'a> {
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    pub assignment_source_revision: u64,
    pub template: Option<ActivityTemplateKey>,
    pub runtime: SharedOwner<'a, tokio::sync::Mutex<ChannelRuntimeV1>>,
    pub door: SharedOwner<'a, tokio::sync::Mutex<crate::world_runtime::LocalObjectRuntime>>,
    pub states: Arc<ChannelSessionStates>,
    pub required_capabilities: Arc<super::world_required_capabilities::BoundRequiredCapabilities>,
    pub lane: crate::durability::spell_owner_commit::SpellLane,
    pub assets: ActivityRuntimeAssets<'a>,
}

/// A committed connection successor. The pending record is retained until its
/// exact source connection crosses the wire barrier; taking it is not authority.
#[derive(Debug, Clone)]
pub struct ActivityConnectionSwitch {
    pub source: AdmittedSession,
    pub destination: AdmittedSession,
    pub payload: Vec<u8>,
    pub movement_effect_start: Option<u64>,
}

#[derive(Default)]
pub struct ActivityRuntimeRegistry<'a> {
    pub boss_rooms_after: Mutex<Option<[u8; 16]>>,
    pub departed_after: Mutex<Option<crate::durability::activity_handoff::DepartedActivityCursor>>,
    pub departed_retirement_after: Mutex<Option<[u8; 16]>>,
    pub soulpit_after: std::sync::Mutex<Option<[u8; 16]>>,
    pub soulpit_transitions: tokio::sync::Mutex<()>,
    soulpit_template:
        Mutex<Option<&'a crate::content::soulpit_activity::QualifiedSoulpitActivityTemplate>>,
    /// One source-script cache across this generation's derived room copies.
    /// Values are detached helper DATA, never Player payloads or canonical KV/icons.
    rotten_area_caches: Mutex<
        HashMap<
            super::monster_profile_cycle::rotten_area::CacheKey,
            Arc<Mutex<super::monster_profile_cycle::rotten_area::SharedCache>>,
        >,
    >,
    source_rooms: Mutex<HashMap<&'static str, &'a crate::content::QualifiedNativeEntryRoom>>,
    templates: Mutex<
        HashMap<
            String,
            &'a crate::content::bosses::activity_template::QualifiedActivityRoomTemplate,
        >,
    >,
    runtimes: Mutex<HashMap<ScopeKey, RegisteredRuntime<'a>>>,
    pub connections: Mutex<HashMap<GameSessionId, AdmittedSession>>,
    pub pending: Mutex<HashMap<GameSessionId, ActivityConnectionSwitch>>,
    pub attempts: Mutex<
        HashMap<
            super::native_activity::ActivityAttemptKey,
            Arc<tokio::sync::Mutex<super::native_activity::NativeActivityAttempt<'a>>>,
        >,
    >,
    pub successors: Mutex<HashMap<GameSessionId, ActivityConnectionLineage>>,
    // Only current offline successors retain account identity. Historical
    // transport aliases are not an account directory and may be pruned.
    pub offline_accounts: Mutex<
        HashMap<
            GameSessionId,
            (
                crate::durability::item_transfer::CurrentCharacterItemFence,
                [u8; 16],
            ),
        >,
    >,
    pub returns: Mutex<
        HashMap<
            super::native_activity_return::ActivityReturnAttemptKey,
            Arc<tokio::sync::Mutex<super::native_activity_return::NativeActivityReturnAttempt<'a>>>,
        >,
    >,
    /// Server recovery proposals survive SQL cancellation/unknown commit.
    pub departed_recoveries:
        Mutex<HashMap<GameSessionId, crate::durability::activity_handoff::ActivityRecoveryRequest>>,
    pub recoveries:
        Mutex<HashMap<Vec<u8>, Arc<super::activity_recovery_admission::NativeActivityRecovery>>>,
    /// Serializes multi-owner handoff preparation, never ordinary gameplay.
    pub transitions: tokio::sync::Mutex<()>,
    pub changed: tokio::sync::Notify,
}

/// Only a later accepted command or an already terminal session can discard a
/// definite refusal. Its native abort has completed and it owns no remaining
/// physical, spell or kill-release token. Unknown and committed attempts are
/// never selected by this policy.
#[derive(Clone, Copy)]
pub enum ActivityRefusalPrune {
    BeforeCommand {
        session: GameSessionId,
        connection_generation: u64,
        command: u64,
    },
    Terminal(GameSessionId),
}

impl ActivityRefusalPrune {
    pub fn includes(self, session: GameSessionId, generation: u64, command: Option<u64>) -> bool {
        match self {
            Self::BeforeCommand {
                session: current,
                connection_generation,
                command: next,
            } => {
                session == current
                    && generation <= connection_generation
                    && command.is_some_and(|old| old < next)
            }
            Self::Terminal(current) => session == current,
        }
    }
}

impl<'a> ActivityRuntimeRegistry<'a> {
    pub fn register_soulpit_template(
        &self,
        template: &'a crate::content::soulpit_activity::QualifiedSoulpitActivityTemplate,
    ) -> Result<(), ()> {
        let mut current = self.soulpit_template.lock().map_err(|_| ())?;
        if current.is_some_and(|existing| !std::ptr::eq(existing, template)) {
            return Err(());
        }
        *current = Some(template);
        Ok(())
    }

    pub fn soulpit_template(
        &self,
    ) -> Option<&'a crate::content::soulpit_activity::QualifiedSoulpitActivityTemplate> {
        *self.soulpit_template.lock().ok()?
    }
    pub fn gc_rotten_area_caches(&self, world: [u8; 16], now_us: u64) {
        let Ok(mut caches) = self.rotten_area_caches.lock() else {
            return;
        };
        caches.retain(|key, cache| {
            if key.0 != world {
                return true;
            }
            let Ok(mut current) = cache.lock() else {
                return true;
            };
            if current.busy.is_some() {
                return true;
            }
            current.data.gc(now_us);
            !current.data.empty() || Arc::strong_count(cache) > 1
        });
    }
    pub fn rotten_area_cache(
        &self,
        key: super::monster_profile_cycle::rotten_area::CacheKey,
    ) -> Option<Arc<Mutex<super::monster_profile_cycle::rotten_area::SharedCache>>> {
        let mut caches = self.rotten_area_caches.lock().ok()?;
        Some(Arc::clone(caches.entry(key).or_default()))
    }
    pub fn register_source_room(
        &self,
        source: crate::content::bosses::activity_template::PinnedActivitySourceRoom,
        room: &'a crate::content::QualifiedNativeEntryRoom,
    ) -> Result<(), ()> {
        let mut rooms = self.source_rooms.lock().map_err(|_| ())?;
        if let Some(previous) = rooms.get(source.name()) {
            return std::ptr::eq(*previous, room).then_some(()).ok_or(());
        }
        rooms.insert(source.name(), room);
        Ok(())
    }

    pub fn source_room(
        &self,
        source: crate::content::bosses::activity_template::PinnedActivitySourceRoom,
    ) -> Option<&'a crate::content::QualifiedNativeEntryRoom> {
        self.source_rooms.lock().ok()?.get(source.name()).copied()
    }

    /// A new mutable Map owner for a fresh Instance, rebuilt only from the sealed
    /// donor capture and the current compatible Item/Content owner. No allocation
    /// or placement grant is issued by this factual factory.
    pub fn fresh_source_room(
        &self,
        source: crate::content::bosses::activity_template::PinnedActivitySourceRoom,
        active: &crate::content::ActiveGeneration,
        scope: RuntimeScopeRefV1,
    ) -> Result<Arc<crate::content::QualifiedNativeEntryRoom>, ()> {
        if !matches!(scope, RuntimeScopeRefV1::Instance { .. }) {
            return Err(());
        }
        let template = self.source_room(source).ok_or(())?;
        let source_room = active
            .qualify_activity_source_room(template, source)
            .map_err(|_| ())?;
        source_bundle::qualify_for_scope(&source_room, source, active, scope).map(Arc::new)
    }

    pub fn register_template(
        &self,
        template: &'a crate::content::bosses::activity_template::QualifiedActivityRoomTemplate,
    ) -> Result<(), ()> {
        let mut templates = self.templates.lock().map_err(|_| ())?;
        if let Some(existing) = templates.get(template.template_key()) {
            return if std::ptr::eq(*existing, template) {
                Ok(())
            } else {
                Err(())
            };
        }
        templates.insert(template.template_key().into(), template);
        Ok(())
    }
    pub fn template(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<&'a crate::content::bosses::activity_template::QualifiedActivityRoomTemplate> {
        let template = *self.templates.lock().ok()?.get(key)?;
        (template.template_revision() == revision).then_some(template)
    }

    pub fn get(&self, scope: RuntimeScopeRefV1, generation: u64) -> Option<RegisteredRuntime<'a>> {
        self.runtimes
            .lock()
            .ok()?
            .get(&ScopeKey::new(scope, generation))
            .cloned()
    }

    pub fn insert(&self, owner: RegisteredRuntime<'a>) -> Result<(), ()> {
        let key = ScopeKey::new(owner.scope, owner.generation);
        let mut owners = self.runtimes.lock().map_err(|_| ())?;
        if let Some(existing) = owners.get(&key) {
            return if std::ptr::eq(&*existing.runtime, &*owner.runtime)
                && Arc::ptr_eq(&existing.states, &owner.states)
                && existing.template == owner.template
            {
                Ok(())
            } else {
                Err(())
            };
        }
        // A new ownership generation needs a separately retired old runtime;
        // registration never silently swaps a live owner under its sessions.
        if owners
            .values()
            .any(|existing| existing.scope == owner.scope)
        {
            return Err(());
        }
        owners.try_reserve(1).map_err(|_| ())?;
        owners.insert(key, owner);
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn retire_and_remove(
        &self,
        owner: &RegisteredRuntime<'a>,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
    ) -> Result<(), ()> {
        let key = ScopeKey::new(owner.scope, owner.generation);
        let mut owners = self.runtimes.lock().map_err(|_| ())?;
        let Some(current) = owners.get(&key) else {
            return Ok(());
        };
        if current.template.is_none()
            || !std::ptr::eq(&*current.runtime, &*owner.runtime)
            || !runtime.activity_retirement_empty().map_err(|_| ())?
        {
            return Err(());
        }
        // No cancellation point or fallible acquisition separates invalidating
        // the native owner from removing its exact registry entry.
        runtime.retire_owner_cycle();
        owners.remove(&key);
        self.changed.notify_waiters();
        Ok(())
    }

    /// Whether this exact runtime was retired after the caller took its handle. A
    /// poisoned registry proves nothing, so it answers `false`.
    pub fn was_retired(&self, owner: &RegisteredRuntime<'a>) -> bool {
        self.runtimes.lock().is_ok_and(|owners| {
            !owners
                .get(&ScopeKey::new(owner.scope, owner.generation))
                .is_some_and(|current| std::ptr::eq(&*current.runtime, &*owner.runtime))
        })
    }

    pub fn activity_owners(&self) -> Result<Vec<RegisteredRuntime<'a>>, ()> {
        let owners = self.runtimes.lock().map_err(|_| ())?;
        Ok(owners
            .values()
            .filter(|owner| owner.template.is_some())
            .cloned()
            .collect())
    }

    pub fn remember(&self, admitted: AdmittedSession) -> Result<(), ()> {
        let (Some(actor), Some(fence), Some(controller)) = (
            admitted.runtime_actor,
            admitted.item_fence,
            admitted.controller,
        ) else {
            return Ok(());
        };
        if actor.runtime_scope() != fence.runtime_scope
            || actor.scope_generation() != fence.scope_ownership_generation
        {
            // House custody retains its separate existing carrier/transport path.
            return Ok(());
        }
        if matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            && !admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1)
            && !admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::daily_boost::CAPABILITY_DAILY_BOOST_V1)
        {
            // Only commands that use the current-connection registry need a Channel entry.
            return Ok(());
        }
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Err(());
        }
        let mut sessions = self.connections.lock().map_err(|_| ())?;
        if let Some(old) = sessions.get(&admitted.game_session_id)
            && (old.continuity.connection_generation > admitted.continuity.connection_generation
                || (old.continuity.connection_generation
                    == admitted.continuity.connection_generation
                    && old
                        .controller
                        .is_some_and(|old| old.transport != controller.transport)))
        {
            return Err(());
        }
        let mut accounts = self.offline_accounts.lock().map_err(|_| ())?;
        sessions.try_reserve(1).map_err(|_| ())?;
        sessions.insert(admitted.game_session_id, admitted);
        accounts.remove(&admitted.game_session_id);
        Ok(())
    }

    /// This follows only this process's exact controlled connection chain. A
    /// later reconnect has another transport/generation and cannot be selected
    /// for control loss by an obsolete socket's cancellation.
    pub fn current_connection(&self, source: AdmittedSession) -> AdmittedSession {
        let Ok(successors) = self.successors.lock() else {
            return source;
        };
        current_connection(&successors, source)
    }

    /// An already committed offline return has no transport and emits no wire
    /// barrier. Retain its exact predecessor so the old grace lifecycle follows
    /// the new owner without selecting a later reconnect generation.
    pub fn remember_offline_return(
        &self,
        source: AdmittedSession,
        next: AdmittedSession,
    ) -> Result<(), ()> {
        let (Some(old_fence), Some(new_fence), Some(actor)) =
            (source.item_fence, next.item_fence, next.runtime_actor)
        else {
            return Err(());
        };
        if next.controller.is_some()
            || source.game_session_id == next.game_session_id
            || old_fence.character_id != new_fence.character_id
            || old_fence.game_session_id != source.game_session_id
            || new_fence.game_session_id != next.game_session_id
            || old_fence.runtime_scope == new_fence.runtime_scope
            || old_fence.runtime_scope.world_id() != new_fence.runtime_scope.world_id()
            || old_fence.character_lease_generation.checked_add(1)
                != Some(new_fence.character_lease_generation)
            || new_fence.connection_generation.get() != 1
            || next.continuity.connection_generation != 1
            || actor.runtime_scope() != new_fence.runtime_scope
            || actor.scope_generation() != new_fence.scope_ownership_generation
            || source.continuity.selected_capabilities != next.continuity.selected_capabilities
        {
            return Err(());
        }
        let mut pending = self.pending.lock().map_err(|_| ())?;
        let mut successors = self.successors.lock().map_err(|_| ())?;
        let mut sessions = self.connections.lock().map_err(|_| ())?;
        let Some(registered) = sessions.get(&source.game_session_id) else {
            // A completed attempt is published repeatedly until room retirement.
            // Only its first publication has a registered source; a later replay
            // must not recreate removed aliases, offline state or playable control.
            return Ok(());
        };
        if !same_connection(*registered, source) {
            return Err(());
        }
        if let Some(lineage) = successors.get(&source.game_session_id) {
            return if same_connection(lineage.source, source) && lineage.destination == next {
                Ok(())
            } else {
                Err(())
            };
        }
        if sessions.contains_key(&next.game_session_id) {
            return Err(());
        }
        let mut accounts = self.offline_accounts.lock().map_err(|_| ())?;
        let account = match source.controller {
            Some(controller) => controller.account_id,
            None => accounts
                .get(&source.game_session_id)
                .filter(|(fence, _)| Some(*fence) == source.item_fence)
                .map(|(_, account)| *account)
                .ok_or(())?,
        };
        successors.try_reserve(1).map_err(|_| ())?;
        sessions.try_reserve(1).map_err(|_| ())?;
        accounts.try_reserve(1).map_err(|_| ())?;
        advance_lineage(&mut successors, source, next);
        // The existing loss/grace loop may retain this source snapshot after
        // its transport ended. Keep that lifecycle root until its proven end.
        successors.insert(
            source.game_session_id,
            ActivityConnectionLineage {
                source,
                destination: next,
                root: true,
            },
        );
        sessions.remove(&source.game_session_id);
        sessions.insert(next.game_session_id, next);
        accounts.remove(&source.game_session_id);
        accounts.insert(next.game_session_id, (new_fence, account));
        pending.remove(&source.game_session_id);
        prune_delivered_lineage(&mut successors, &pending);
        drop(accounts);
        drop(sessions);
        drop(successors);
        drop(pending);
        self.forget_source_commands(source);
        self.changed.notify_waiters();
        Ok(())
    }

    /// Account identity is retained for the exact current offline successor,
    /// independently of playable control and of historical wire aliases.
    pub fn account_for(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        if let Some(controller) = admitted.controller {
            return Some(controller.account_id);
        }
        let accounts = self.offline_accounts.lock().ok()?;
        let (fence, account) = accounts.get(&admitted.game_session_id)?;
        (Some(*fence) == admitted.item_fence).then_some(*account)
    }

    /// Called synchronously after the existing terminal owner removed this exact
    /// actor. A mere disconnect, handoff receipt or failed release never gets here.
    pub fn forget_terminal_connection(&self, session: GameSessionId, actor: ExactActorRef) {
        if let Ok(mut sessions) = self.connections.lock()
            && sessions
                .get(&session)
                .is_some_and(|held| held.runtime_actor == Some(actor))
        {
            sessions.remove(&session);
            if let Ok(mut accounts) = self.offline_accounts.lock() {
                accounts.remove(&session);
            }
        }
        // The listener may still hold an earlier snapshot while reconciling
        // this terminal result. Its completion hook, not actor removal alone,
        // releases the last exact socket/lifecycle alias and pending barrier.
    }

    /// Forget ingress only after the old session's committed handoff. An open
    /// source stream owns its Arc independently and can finish its result; the
    /// directory cannot retain one obsolete stream for every past room visit.
    fn forget_source_commands(&self, source: AdmittedSession) {
        let Some(fence) = source.item_fence else {
            return;
        };
        if let Some(owner) = self.get(fence.runtime_scope, fence.scope_ownership_generation.get()) {
            owner.states.command_ingress.forget(source.game_session_id);
        }
    }

    /// The listener calls this only once no more socket/loss/grace callbacks can
    /// reference this exact chain. Unknown operations and cancelled lifecycles
    /// do not call it. Durable rows, current connections and owner tokens stay.
    pub fn finish_connection_lineage(&self, ended: AdmittedSession) -> Result<(), ()> {
        let mut pending = self.pending.lock().map_err(|_| ())?;
        let mut successors = self.successors.lock().map_err(|_| ())?;
        let mut sessions = self.connections.lock().map_err(|_| ())?;
        let target = current_connection(&successors, ended);
        let mut old_sources = Vec::new();
        old_sources.try_reserve(pending.len()).map_err(|_| ())?;
        pending.retain(|_, switch| {
            if same_connection(current_connection(&successors, switch.source), target) {
                if sessions
                    .get(&switch.source.game_session_id)
                    .is_some_and(|held| same_connection(*held, switch.source))
                {
                    sessions.remove(&switch.source.game_session_id);
                }
                old_sources.push(switch.source);
                false
            } else {
                true
            }
        });
        successors.retain(|_, lineage| !same_connection(lineage.destination, target));
        prune_delivered_lineage(&mut successors, &pending);
        drop(sessions);
        drop(successors);
        drop(pending);
        for source in old_sources {
            self.forget_source_commands(source);
        }
        Ok(())
    }

    pub fn connection(&self, session: GameSessionId) -> Option<AdmittedSession> {
        self.connections.lock().ok()?.get(&session).copied()
    }

    pub fn stage_switch(&self, switch: ActivityConnectionSwitch) -> Result<(), ()> {
        let source = switch.source;
        let next = switch.destination;
        let (Some(old_controller), Some(new_controller), Some(old_fence), Some(new_fence)) = (
            source.controller,
            next.controller,
            source.item_fence,
            next.item_fence,
        ) else {
            return Err(());
        };
        if source.game_session_id == next.game_session_id
            || old_controller.account_id != new_controller.account_id
            || old_controller.transport == new_controller.transport
            || old_fence.character_id != new_fence.character_id
            || old_fence.runtime_scope == new_fence.runtime_scope
            || old_fence.character_lease_generation.checked_add(1)
                != Some(new_fence.character_lease_generation)
            || new_fence.game_session_id != next.game_session_id
            || new_fence.connection_generation.get() != next.continuity.connection_generation
            || next.continuity.next_command_id != 1
            || next.continuity.server_sequence != 0
            || next.continuity.selected_capabilities != source.continuity.selected_capabilities
            || next.runtime_actor.is_none_or(|actor| {
                actor.runtime_scope() != new_fence.runtime_scope
                    || actor.scope_generation() != new_fence.scope_ownership_generation
            })
        {
            return Err(());
        }
        let mut pending = self.pending.lock().map_err(|_| ())?;
        if let Some(old) = pending.get(&source.game_session_id) {
            return if old.source == source
                && old.destination == next
                && old.payload == switch.payload
            {
                Ok(())
            } else {
                Err(())
            };
        }
        let mut successors = self.successors.lock().map_err(|_| ())?;
        let mut sessions = self.connections.lock().map_err(|_| ())?;
        let Some(registered) = sessions.get(&source.game_session_id) else {
            // A retained committed result can outlive its delivered/pruned
            // source. It is already installed, never a fresh publication grant.
            return Ok(());
        };
        if !same_connection(*registered, source) {
            return Err(());
        }
        if let Some(lineage) = successors.get(&source.game_session_id) {
            return if same_connection(lineage.source, source) && lineage.destination == next {
                Ok(())
            } else {
                Err(())
            };
        }
        if sessions
            .get(&next.game_session_id)
            .is_some_and(|held| !same_connection(*held, next))
        {
            return Err(());
        }
        pending.try_reserve(1).map_err(|_| ())?;
        successors.try_reserve(1).map_err(|_| ())?;
        sessions.try_reserve(1).map_err(|_| ())?;
        // SQL and physical installation already committed this destination.
        // Keep the original physical socket root, but compress delivered hops
        // instead of retaining two AdmittedSession values for every past visit.
        let continued = advance_lineage(&mut successors, source, next);
        sessions.insert(next.game_session_id, next);
        successors.insert(
            source.game_session_id,
            ActivityConnectionLineage {
                source,
                destination: next,
                root: !continued,
            },
        );
        pending.insert(source.game_session_id, switch);
        prune_delivered_lineage(&mut successors, &pending);
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn pending_switch(
        &self,
        source: AdmittedSession,
    ) -> Result<Option<ActivityConnectionSwitch>, ()> {
        let pending = self.pending.lock().map_err(|_| ())?;
        let Some(switch) = pending.get(&source.game_session_id) else {
            return Ok(None);
        };
        if switch.source.controller != source.controller
            || switch.source.item_fence != source.item_fence
            || switch.source.runtime_actor != source.runtime_actor
            || switch.source.continuity.connection_generation
                != source.continuity.connection_generation
        {
            return Err(());
        }
        Ok(Some(switch.clone()))
    }

    pub fn finish_switch(
        &self,
        source: AdmittedSession,
        destination: AdmittedSession,
    ) -> Result<(), ()> {
        let mut pending = self.pending.lock().map_err(|_| ())?;
        let current = pending.get(&source.game_session_id).ok_or(())?;
        if !same_connection(current.source, source) || current.destination != destination {
            return Err(());
        }
        let mut successors = self.successors.lock().map_err(|_| ())?;
        let mut sessions = self.connections.lock().map_err(|_| ())?;
        // First publication made the actual destination visible. Repeating
        // remember here could downgrade a reconnect or resurrect an actor that
        // already returned/terminated while this earlier barrier was in flight.
        pending.remove(&source.game_session_id);
        if sessions
            .get(&source.game_session_id)
            .is_some_and(|held| same_connection(*held, source))
        {
            sessions.remove(&source.game_session_id);
        }
        prune_delivered_lineage(&mut successors, &pending);
        drop(sessions);
        drop(successors);
        drop(pending);
        self.forget_source_commands(source);
        Ok(())
    }
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub fn runtime_view(&self, owner: &RegisteredRuntime<'a>) -> Self {
        let mut view = self.clone();
        view.runtime = owner.runtime.clone();
        view.door = owner.door.clone();
        view.states = Arc::clone(&owner.states);
        view.required_capabilities = Arc::clone(&owner.required_capabilities);
        view.spell_lane = owner.lane.clone();
        view.movement_cells = owner.assets.movement_cells.clone();
        view.rooms = owner.assets.rooms.clone();
        if let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = owner.scope
        {
            view.world_id = world_id;
            view.channel_id = channel_id;
        }
        view
    }
}

fn move_session_entry<T>(
    source: &Mutex<HashMap<GameSessionId, T>>,
    destination: &Mutex<HashMap<GameSessionId, T>>,
    old: GameSessionId,
    new: GameSessionId,
) -> Result<(), ()> {
    let mut source = source.lock().map_err(|_| ())?;
    let mut destination = destination.lock().map_err(|_| ())?;
    if destination.contains_key(&new) {
        // Retry after another post-commit owner was unavailable; an owned entry
        // already moved is never cloned or overwritten from stale state.
        return if source.contains_key(&old) {
            Err(())
        } else {
            Ok(())
        };
    }
    destination.try_reserve(1).map_err(|_| ())?;
    if let Some(value) = source.remove(&old) {
        destination.insert(new, value);
    }
    Ok(())
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub async fn transfer_activity_session_state(
        &self,
        destination: &Self,
        source: AdmittedSession,
        next: AdmittedSession,
    ) -> Result<(), ()> {
        let old = source.game_session_id;
        let new = next.game_session_id;
        let actor = next.runtime_actor.ok_or(())?;
        let source_actor = source.runtime_actor.ok_or(())?;
        let character = source.item_fence.ok_or(())?.character_id;
        if next.item_fence.ok_or(())?.character_id != character {
            return Err(());
        }
        self.transfer_activity_equipment_clocks(destination, old, new)
            .await;
        move_session_entry(
            &self.states.progression_sessions,
            &destination.states.progression_sessions,
            old,
            new,
        )?;
        move_session_entry(
            &self.states.quest_sessions,
            &destination.states.quest_sessions,
            old,
            new,
        )?;
        move_session_entry(
            &self.states.wheel_sessions,
            &destination.states.wheel_sessions,
            old,
            new,
        )?;
        move_session_entry(
            &self.states.atelier_sessions,
            &destination.states.atelier_sessions,
            old,
            new,
        )?;
        move_session_entry(
            &self.states.proficiencies,
            &destination.states.proficiencies,
            old,
            new,
        )?;
        self.states.resting_areas.transfer_activity(
            &destination.states.resting_areas,
            old,
            new,
            source_actor,
            actor,
        )?;
        // The frozen equipment witness belongs to the same contributor owner as
        // later kills. Rebind only this authenticated physical successor; pending
        // old deaths retain their original contributor/session witnesses.
        let equipment = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .activity_proficiency_equipment(source_actor, old);
        if let Some((revision, weapon)) = equipment {
            destination
                .states
                .attack
                .lock()
                .await
                .kills()
                .proficiency_equipment(actor, new, revision, weapon.as_deref());
        }
        let equipment = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .1
            .lock()
            .ok()
            .and_then(|cache| cache.equipment_for(source_actor, old));
        if let Some(equipment) = equipment {
            let runtime = destination.runtime.lock().await;
            let attack = destination.states.attack.lock().await;
            if let Ok(mut cache) = attack.kills().1.lock() {
                cache.install_equipment(&runtime, actor, new, equipment);
            }
        }
        {
            let mut from = self.states.premium_sessions.lock().map_err(|_| ())?;
            let mut to = destination.states.premium_sessions.lock().map_err(|_| ())?;
            from.transfer_activity(&mut to, old, new);
        }
        self.transfer_activity_position(destination, old, new, actor, character)
            .await?;
        if next.controller.is_none() {
            self.states
                .transfer_lost_to(&destination.states, old, next)?;
        }
        // Settlement publishes these effects before releasing its recipient
        // revisions/lane. These same guards remain held across this move, so a
        // committed kill cannot strand a late mark on the retired source owner.
        self.states
            .level_refresh
            .transfer_activity(&destination.states.level_refresh, character)?;
        self.states
            .title_refresh
            .transfer_activity(&destination.states.title_refresh, character)?;
        self.states
            .soul_kills
            .transfer_activity(&destination.states.soul_kills, character)?;
        self.states
            .cyclopedia_tracker_refresh
            .transfer_activity(&destination.states.cyclopedia_tracker_refresh, character)?;
        destination.states.command_ingress.admit(new);
        self.states.appearance_commands.forget(old);
        self.states.chat.forget(old);
        self.states.player_trades.forget(old);
        self.states.inspection_permissions.forget(old);
        self.states.npc_conversations.forget(old);
        self.states.tutorial_sessions.forget(old);
        self.states.newhaven_travel.forget(old);
        // What the rules refused until the move cannot be written for the old session any more.
        self.close_script_debts(old);
        if Arc::ptr_eq(
            &self.states.server_messages,
            &destination.states.server_messages,
        ) {
            self.states
                .server_messages
                .transfer_connection(source, next)?;
        }
        destination.states.gameplay_idle_presence.observe(next);
        self.states.gameplay_idle_presence.forget(old);
        // The physical transfer clears session-bound projections. Reload the
        // durable selection under the new actor/session fence before publishing
        // an active successor; the old session's cache cannot authorize it.
        // An offline return is hydrated by its ordinary fresh admission later.
        if next.controller.is_some() && !destination.admit_hazard(next).await {
            return Err(());
        }
        Ok(())
    }
}
