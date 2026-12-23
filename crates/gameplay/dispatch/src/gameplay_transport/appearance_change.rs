//! Native appearance commands. Retained intents never rebase at a newer Character root.
#[path = "appearance_change/catalogue.rs"]
pub(super) mod catalogue;
#[path = "appearance_change/command_replay.rs"]
mod command_replay;
#[path = "appearance_change/familiar.rs"]
mod familiar;
#[path = "appearance_change/observation.rs"]
pub mod observation;
#[path = "appearance_change/offer.rs"]
pub(super) mod offer;
use super::connection::UseCommand;
use super::*;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::{AppearanceContent, AppearanceSelection, Sex};
use crate::durability::character_appearance::{
    AppearanceChangeOccurrence, AppearanceChangeOutcome, AppearanceChangeRequest,
    AppearanceValidationContext, AppearanceWriteError, CurrentCharacterAppearance,
    DurableAppearanceSelection,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_protocol_oteryn::{appearance as wire, refusal_detail::RefusalDetail};
use std::collections::BTreeMap;

pub(crate) struct PreparedChange {
    command: u64,
    change: wire::Change,
    fence: CurrentCharacterGameplayFence,
    request: AppearanceChangeRequest,
    sex: Sex,
    content: NativeCosmeticsView,
}
#[derive(Default)]
pub struct AppearanceCommands(
    std::sync::Mutex<BTreeMap<GameSessionId, PreparedChange>>,
    std::sync::Mutex<BTreeMap<GameSessionId, u64>>,
);

#[cfg(test)]
tokio::task_local! {
    pub(super) static MOUNT_RUNTIME_TURN: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(crate) async fn dispatch_mount<A: super::connection::FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
) -> Result<(), RefusalDetail> {
    let riding = oteryn_protocol_oteryn::actor_motion::decode_mount(payload)
        .map_err(|_| RefusalDetail::InvalidRequest)?;
    authority.mount(actor, command, riding).await
}

impl AppearanceCommands {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn prepared_for_test(&self, session: GameSessionId) -> bool {
        self.0.lock().is_ok_and(|commands| commands.contains_key(&session))
    }

    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.remove(&session);
        }
        self.settle_projection(session, u64::MAX);
    }

    fn remember_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock() {
            projections.entry(session).and_modify(|pending| *pending = (*pending).max(command)).or_insert(command);
        }
    }

    fn settle_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock()
            && projections.get(&session).is_some_and(|pending| *pending <= command)
        {
            projections.remove(&session);
        }
    }

    fn settle(&self, session: GameSessionId, command: u64) {
        if let Ok(mut commands) = self.0.lock()
            && commands
                .get(&session)
                .is_some_and(|pending| pending.command == command)
        {
            commands.remove(&session);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn rented_mount(
        &self,
        fence: CurrentCharacterGameplayFence,
        content: &NativeCosmeticsView,
    ) -> Result<Option<(u32, u16, std::time::Instant)>, crate::durability::DurabilityError> {
        if !matches!(fence.runtime_scope, crate::foundation::RuntimeScopeRefV1::Channel { .. }) {
            return Ok(None);
        }
        // Anchor the local deadline before the durable read so latency cannot extend a lease.
        let observed = std::time::Instant::now();
        let rental = self.root.station_horse_rental(self.character, self.holder, fence).await?;
        Ok(rental.and_then(|(variant, seconds)| {
            let key = oteryn_gameplay_quests::quest::authored_bindings::HORSE_RENTAL_MOUNTS
                .get(usize::from(variant))?;
            let (mount, bonus, _) = content.mount_metadata(key)?;
            Some((mount, bonus, observed.checked_add(std::time::Duration::from_secs(seconds))?))
        }))
    }

    pub(super) async fn current_mount(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u32> {
        let (_, content) = self.appearance_context()?;
        let fence = super::character_gameplay_fence::current(self, session, false).await?;
        let state = self
            .root
            .read_current_character_appearance_state(
                self.character,
                self.holder,
                fence,
                content.earned_grant_keys(),
            )
            .await
            .ok()?;
        let (base, _) = catalogue::base(&content, &state);
        let permanent = base.mount_key.as_deref().and_then(|key| content.mount_metadata(key));
        let rental = if permanent.is_none() {
            self.rented_mount(fence, &content).await.ok()?
        } else {
            None
        };
        let runtime = self.runtime.lock().await;
        if !current_runtime(&runtime, actor, session, &fence, &content) {
            return None;
        }
        if let Some((mount, _, expires)) = rental
            && std::time::Instant::now() < expires
        {
            return Some(mount);
        }
        Some(permanent.map_or(0, |mount| mount.0))
    }

    pub(super) async fn set_mount(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        riding: bool,
    ) -> Result<(), RefusalDetail> {
        use crate::foundation::RuntimeScopeRefV1;

        let session = command.game_session_id;
        let fence = super::character_gameplay_fence::current_once(self, session, false)
            .await
            .map_err(|error| match error {
                crate::durability::DurabilityError::CommitRejected => RefusalDetail::AuthorityChanged,
                _ => RefusalDetail::Unavailable,
            })?
            .filter(|fence| command.item_fence == Some(fence.item_fence()))
            .ok_or(RefusalDetail::AuthorityChanged)?;
        let (_, content) = self.appearance_context().ok_or(RefusalDetail::Unavailable)?;
        let state = observation::read_state(self, fence, content.earned_grant_keys())
            .await
            .map_err(|_| RefusalDetail::Unavailable)?
            .ok_or(RefusalDetail::Unavailable)?;
        let (base, _) = catalogue::base(&content, &state);
        let permanent = base
            .mount_key
            .as_deref()
            .and_then(|key| content.mount_metadata(key));
        let rental = if riding && permanent.is_none() {
            self.rented_mount(fence, &content)
                .await
                .map_err(|_| RefusalDetail::Unavailable)?
        } else {
            None
        };
        let selected_mount = if riding {
            match (permanent, rental) {
                (Some((look, bonus, _)), _) | (None, Some((look, bonus, _))) => Ok((look, bonus)),
                (None, None) if base.mount_key.is_some() => Err(RefusalDetail::Unavailable),
                (None, None) => Err(RefusalDetail::NoUsableMount),
            }
        } else {
            Ok((0, 0))
        };
        #[cfg(test)]
        if let Ok(turn) = MOUNT_RUNTIME_TURN.try_with(std::sync::Arc::clone) {
            let (reached, proceed) = &*turn;
            reached.notify_one();
            proceed.notified().await;
        }
        let mut runtime = self.runtime.lock().await;
        if runtime.content_pin().server_artifact_digest() != content.source_digest() {
            return Err(RefusalDetail::Unavailable);
        }
        let control = match fence.runtime_scope {
            RuntimeScopeRefV1::Channel { .. } => runtime.player_control_facts(actor, session),
            RuntimeScopeRefV1::Instance { .. } => {
                runtime.house_player_control_facts(actor, session)
            }
        }
        .map_err(|_| RefusalDetail::AuthorityChanged)?;
        if control.control_loss.is_some() {
            // Control loss fences writes but keeps the same bound player for grace.
            let lease_matches = |lease: crate::foundation::CharacterLease| {
                lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
            };
            let same_custody = match fence.runtime_scope {
                RuntimeScopeRefV1::Channel { .. } => {
                    fence.runtime_scope == runtime.binding().runtime_scope()
                        && fence.scope_ownership_generation == runtime.binding().scope_generation()
                        && runtime.present_player_lease(actor).is_ok_and(|(current, lease)| {
                            current == session && lease_matches(lease)
                        })
                }
                RuntimeScopeRefV1::Instance { .. } => {
                    runtime.house_actor_state(actor, session).is_ok_and(|state| {
                        state.scope == fence.runtime_scope
                            && state.generation == fence.scope_ownership_generation
                            && lease_matches(state.lease)
                    })
                }
            };
            return Err(if same_custody {
                RefusalDetail::NoPlayerControl
            } else {
                RefusalDetail::AuthorityChanged
            });
        }
        if !observation::current_runtime_for_read(&runtime, actor, session, &fence, &content) {
            return Err(RefusalDetail::AuthorityChanged);
        }
        let (mount, bonus) = selected_mount?;
        if let Some((_, _, expires)) = rental {
            if std::time::Instant::now() >= expires {
                return Err(RefusalDetail::NoUsableMount);
            }
            return runtime
                .set_riding_until(actor, session, mount, bonus, expires)
                .map_err(|_| RefusalDetail::AuthorityChanged);
        }
        match fence.runtime_scope {
            RuntimeScopeRefV1::Instance { .. } =>
                runtime.set_house_riding(actor, session, mount, bonus),
            RuntimeScopeRefV1::Channel { .. } =>
                runtime.set_riding(actor, session, mount, bonus),
        }.map_err(|_| RefusalDetail::AuthorityChanged)
    }

    pub(super) async fn refresh_riding(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<()> {
        let retry = AdmissionRetryBudget::for_command(self.root);
        loop {
            if self.refresh_riding_once(actor, command).await.is_some() {
                return Some(());
            }
            if !retry.retries_unavailable(AdmissionRefusal::Unavailable).await {
                return None;
            }
        }
    }

    async fn refresh_riding_once(&self, actor: ExactActorRef, command: UseCommand) -> Option<()> {
        let riding = self.runtime.lock().await.actor_motion(actor).is_some_and(|motion| motion.2 != 0);
        if !riding {
            return Some(());
        }
        let mount = self.current_mount(actor, command.game_session_id).await?;
        let fence = super::character_gameplay_fence::current(self, command.game_session_id, false).await?;
        self.set_mount(
            actor,
            UseCommand { item_fence: Some(fence.item_fence()), ..command },
            mount != 0,
        ).await.ok()
    }

    pub(super) fn appearance_context(&self) -> Option<(wire::Context, NativeCosmeticsView)> {
        let generation = self.active_generation?;
        let native = generation.native_gameplay()?;
        let view = native.cosmetics()?.clone();
        Some((
            wire::Context {
                content_generation: generation.identity().client_artifact_digest(),
                cosmetics_digest: view.document_sha256(),
            },
            view,
        ))
    }

    pub(super) async fn change_appearance(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        change: wire::Change,
    ) -> Option<wire::ChangeResult> {
        let request = command_replay::request(command, &change)?;
        let Some(admitted) = command.item_fence else {
            return Some(wire::ChangeResult::Rejected);
        };
        if admitted.game_session_id != command.game_session_id {
            return Some(wire::ChangeResult::Rejected);
        }
        let reference = crate::foundation::CommandRef::new(
            command.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        let ingress = &self.states.command_ingress;
        if ingress.pending(reference)
            && ingress
                .bind_use_receipt(
                    reference,
                    &change.encode().ok()?,
                    super::session_ingress::UseReceipt::Appearance(admitted),
                )
                .is_none()
        {
            return Some(wire::ChangeResult::Rejected);
        }
        // The reads before the commit repeat a refused checkout: nothing was issued, and a
        // bare rejection would lose the player's select.
        let revision = crate::domain::CharacterRevision::new(change.expected_root_revision).ok()?;
        match repeat_refused_checkout(self.root, Result::is_err, async || {
            self.root
                .reconcile_character_appearance_request(
                    self.character,
                    admitted.character_id,
                    revision,
                    request.clone(),
                )
                .await
        })
        .await
        {
            Ok(Some(receipt)) => {
                super::command_write::record_committed();
                self.refresh_riding(actor, command).await?;
                self.states.appearance_commands.settle_projection(command.game_session_id, command.command_id);
                self.states.appearance_commands.settle(command.game_session_id, command.command_id);
                return Some(wire::ChangeResult::Committed(receipt.committed_character_revision.get()));
            },
            Ok(None) => {},
            Err(AppearanceWriteError::Unavailable(_) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) => {
                super::command_write::record_read_failed();
                return Some(wire::ChangeResult::Rejected);
            }
            Err(_) => return Some(wire::ChangeResult::Rejected),
        }
        let existing = self
            .states
            .appearance_commands
            .0
            .lock()
            .ok()?
            .get(&command.game_session_id)
            .map(|p| {
                (
                    p.command,
                    p.change.clone(),
                    p.fence,
                    p.request.clone(),
                    p.sex,
                    p.content.clone(),
                )
            });
        let (fence, request, sex, content) = if let Some((
            id,
            original,
            fence,
            request,
            sex,
            content,
        )) = existing
        {
            if id != command.command_id || original != change {
                return Some(wire::ChangeResult::Rejected);
            }
            (fence, request, sex, content)
        } else {
            let fence = match repeat_refused_checkout(self.root, Result::is_err, async || {
                super::character_gameplay_fence::current_once(self, command.game_session_id, false)
                    .await
            })
            .await
            {
                Ok(Some(fence)) => fence,
                Ok(None) => return Some(wire::ChangeResult::Rejected),
                Err(_) => {
                    super::command_write::record_read_failed();
                    return Some(wire::ChangeResult::Rejected);
                }
            };
            if command.item_fence != Some(fence.item_fence()) {
                return Some(wire::ChangeResult::Rejected);
            }
            let Some((context, content)) = self.appearance_context() else {
                return Some(wire::ChangeResult::Rejected);
            };
            if context != change.context
                || fence.expected_character_revision.get() != change.expected_root_revision
                || content.content_revision() != change.content_revision
            {
                return Some(wire::ChangeResult::Rejected);
            }
            let state = match repeat_refused_checkout(self.root, Result::is_err, async || {
                    self.root
                        .read_current_character_appearance_state(
                            self.character,
                            self.holder,
                            fence,
                            content.earned_grant_keys(),
                        )
                        .await
                })
                .await
                {
                    Ok(state) => state,
                    Err(AppearanceWriteError::Unavailable(_) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) => {
                super::command_write::record_read_failed();
                return Some(wire::ChangeResult::Rejected);
            }
                    Err(_) => return Some(wire::ChangeResult::Rejected),
                };
            let request = command_replay::request(command, &change)?;
            if request.before != state.selected {
                return Some(wire::ChangeResult::Rejected);
            }
            let mut commands = self.states.appearance_commands.0.lock().ok()?;
            if commands.contains_key(&command.game_session_id) {
                return None;
            }
            commands.insert(
                command.game_session_id,
                PreparedChange {
                    command: command.command_id,
                    change,
                    fence,
                    request: request.clone(),
                    sex: state.sex,
                    content: content.clone(),
                },
            );
            (fence, request, state.sex, content)
        };
        let current = {
            let runtime = self.runtime.lock().await;
            current_runtime(&runtime, actor, command.game_session_id, &fence, &content)
        };
        if !current {
            self.states.appearance_commands.settle(command.game_session_id, command.command_id);
            return Some(wire::ChangeResult::Rejected);
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_appearance(
                self.root,
                self.character,
                self.holder,
                fence,
                request,
                AppearanceValidationContext {
                    sex,
                    content: content.clone(),
                    content_revision: content.content_revision().to_owned(),
                },
            )
            .await;
        drop(slot);
        let result = match outcome {
            Ok(
                AppearanceChangeOutcome::Committed(receipt)
                | AppearanceChangeOutcome::AlreadyCommitted(receipt),
            ) => Some(wire::ChangeResult::Committed(
                receipt.committed_character_revision.get(),
            )),
            Err(AppearanceWriteError::Unavailable(
                crate::durability::DurabilityError::CommitTransactionTimeout,
            )) => Some(wire::ChangeResult::Rejected),
            Err(AppearanceWriteError::Unavailable(error)) => {
                if super::command_write::record_use_error(&error) {
                    None
                } else {
                    Some(wire::ChangeResult::Rejected)
                }
            }
            Err(AppearanceWriteError::Fence(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(_),
            )) => {
                super::command_write::record_read_failed();
                Some(wire::ChangeResult::Rejected)
            }
            Err(_) => Some(wire::ChangeResult::Rejected),
        };
        if matches!(result, Some(wire::ChangeResult::Committed(_))) {
            super::command_write::record_committed();
            self.refresh_riding(actor, command).await?;
            self.states.appearance_commands.settle_projection(command.game_session_id, command.command_id);
        }
        if result.is_some() {
            self.states.appearance_commands.settle(command.game_session_id, command.command_id);
        }
        result
    }

    pub(super) async fn recover_appearance_command(
        &self,
        reference: crate::foundation::CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        payload: &[u8],
    ) -> Option<()> {
        let change = wire::Change::decode(payload).ok()?;
        let command = UseCommand {
            game_session_id: reference.game_session_id(),
            command_id: reference.command_id().get(),
            item_fence: Some(fence),
        };
        let request = command_replay::request(command, &change)?;
        let result = self.root.reconcile_character_appearance_request(
            self.character,
            fence.character_id,
            crate::domain::CharacterRevision::new(change.expected_root_revision).ok()?,
            request,
        ).await.ok()?;
        let result = result.map_or(wire::ChangeResult::Rejected, |receipt| {
            wire::ChangeResult::Committed(receipt.committed_character_revision.get())
        });
        let commands = &self.states.appearance_commands;
        if matches!(result, wire::ChangeResult::Committed(_)) {
            commands.remember_projection(command.game_session_id, command.command_id);
        }
        commands.settle(command.game_session_id, command.command_id);
        self.states.command_ingress.complete_reconciled(
            reference,
            result == wire::ChangeResult::Rejected,
            &result.encode().ok()?,
        )
    }

    pub(super) async fn refresh_recovered_appearance(
        &self,
        admitted: super::connection::AdmittedSession,
        actor: ExactActorRef,
    ) {
        let session = admitted.game_session_id;
        let command = self.states.appearance_commands.1.lock().ok()
            .and_then(|projections| projections.get(&session).copied());
        if let Some(command_id) = command {
            let command = UseCommand {
                game_session_id: session,
                command_id,
                item_fence: admitted.item_fence,
            };
            if self.refresh_riding(actor, command).await.is_some() {
                self.states.appearance_commands.settle_projection(session, command_id);
            }
        }
    }
}
fn selection(selection: &wire::Selection) -> AppearanceSelection<String> {
    AppearanceSelection {
        outfit_key: selection.outfit_key.clone(),
        colours: selection.colours,
        addons: selection.addons,
        mount_key: selection.mount_key.clone(),
    }
}
fn current_runtime(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: &CurrentCharacterGameplayFence,
    content: &NativeCosmeticsView,
) -> bool {
    runtime.owner_fence().is_ok()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
            })
        && runtime.content_pin().server_artifact_digest() == content.source_digest()
        && fence.runtime_scope == runtime.binding().runtime_scope()
        && fence.scope_ownership_generation == runtime.binding().scope_generation()
}

macro_rules! authority_methods {
    () => {
        fn mount(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _riding: bool) -> impl std::future::Future<Output=Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail>> { async { Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable) } }
        fn appearance_available(&self) -> bool { false }
        fn appearance_observation(&self, _actor: crate::foundation::ExactActorRef, _session: crate::foundation::GameSessionId, _entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { async { None } }
        fn appearance_observation_projected(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, _empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { self.appearance_observation(actor, session, entities) }
        fn appearance_observation_projected_result(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>, _periodic: bool) -> impl std::future::Future<Output=Result<$crate::gameplay_transport::appearance_change::observation::Observation, $crate::gameplay_transport::appearance_change::observation::ObservationError>> { async move { self.appearance_observation_projected(actor, session, empty_outfit, entities).await.ok_or($crate::gameplay_transport::appearance_change::observation::ObservationError::Unavailable) } }
        fn familiar_appearance(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _kind: u32, _payload: &[u8]) -> impl std::future::Future<Output=Option<Vec<u8>>> { async { None } }
        fn appearance_change(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _change: oteryn_protocol_oteryn::appearance::Change) -> impl std::future::Future<Output=Option<oteryn_protocol_oteryn::appearance::ChangeResult>> { async { Some(oteryn_protocol_oteryn::appearance::ChangeResult::Rejected) } }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn mount(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            riding: bool,
        ) -> Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.set_mount(actor, command, riding).await
        }
        fn appearance_available(&self) -> bool {
            self.appearance_context().is_some()
        }
        async fn appearance_observation(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            entities: Vec<EntityRef>,
        ) -> Option<appearance_change::observation::Observation> {
            appearance_change::observation::observe(self, actor, session, false, entities).await
        }
        async fn appearance_observation_projected(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            empty_outfit: bool,
            entities: Vec<EntityRef>,
        ) -> Option<appearance_change::observation::Observation> {
            appearance_change::observation::observe(self, actor, session, empty_outfit, entities)
                .await
        }
        async fn appearance_observation_projected_result(
            &self,
            actor: ExactActorRef,
            session: GameSessionId,
            empty_outfit: bool,
            entities: Vec<EntityRef>,
            periodic: bool,
        ) -> Result<
            appearance_change::observation::Observation,
            appearance_change::observation::ObservationError,
        > {
            appearance_change::observation::observe_result(
                self,
                actor,
                session,
                empty_outfit,
                entities,
                periodic,
            )
            .await
        }
        async fn familiar_appearance(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.familiar_appearance_command(actor, command, kind, payload)
                .await
        }

        async fn appearance_change(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            change: oteryn_protocol_oteryn::appearance::Change,
        ) -> Option<oteryn_protocol_oteryn::appearance::ChangeResult> {
            Box::pin(self.change_appearance(actor, command, change)).await
        }
    };
}
pub(super) use composed_methods;
