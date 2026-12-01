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
use oteryn_protocol_oteryn::appearance as wire;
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
pub struct AppearanceCommands(std::sync::Mutex<BTreeMap<GameSessionId, PreparedChange>>);

pub(crate) async fn dispatch_mount<A: super::connection::FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
) -> Option<bool> {
    let Ok(riding) = oteryn_protocol_oteryn::actor_motion::decode_mount(payload) else {
        return Some(false);
    };
    authority.mount(actor, command, riding).await
}

impl AppearanceCommands {
    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.remove(&session);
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
    ) -> Option<bool> {
        let fence =
            super::character_gameplay_fence::current(self, command.game_session_id, false).await?;
        if command.item_fence != Some(fence.item_fence()) {
            return Some(false);
        }
        let (_, content) = self.appearance_context()?;
        let state = observation::read_state(self, fence, content.earned_grant_keys())
            .await
            .ok()??;
        let (base, _) = catalogue::base(&content, &state);
        let permanent = base.mount_key.as_deref().and_then(|key| content.mount_metadata(key));
        let rental = if riding && permanent.is_none() {
            self.rented_mount(fence, &content).await.ok()?
        } else {
            None
        };
        let (mount, bonus) = if riding {
            match (permanent, rental) {
                (Some((mount, bonus, _)), _) | (None, Some((mount, bonus, _))) => (mount, bonus),
                (None, None) => return Some(false),
            }
        } else {
            (0, 0)
        };
        let mut runtime = self.runtime.lock().await;
        if !observation::current_runtime_for_read(
            &runtime,
            actor,
            command.game_session_id,
            &fence,
            &content,
        ) {
            return Some(false);
        }
        if let Some((mount, bonus, expires)) = rental {
            return Some(std::time::Instant::now() < expires
                && runtime.set_riding_until(actor, command.game_session_id, mount, bonus, expires).is_ok());
        }
        let result = match fence.runtime_scope {
            crate::foundation::RuntimeScopeRefV1::Instance { .. } =>
                runtime.set_house_riding(actor, command.game_session_id, mount, bonus),
            crate::foundation::RuntimeScopeRefV1::Channel { .. } =>
                runtime.set_riding(actor, command.game_session_id, mount, bonus),
        };
        Some(result.is_ok())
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
        ).await?.then_some(())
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
        match self.root.reconcile_character_appearance_request(
            self.character,
            admitted.character_id,
            crate::domain::CharacterRevision::new(change.expected_root_revision).ok()?,
            request,
        ).await {
            Ok(Some(receipt)) => {
                self.refresh_riding(actor, command).await?;
                self.states.appearance_commands.settle(command.game_session_id, command.command_id);
                return Some(wire::ChangeResult::Committed(receipt.committed_character_revision.get()));
            },
            Ok(None) => {},
            Err(AppearanceWriteError::Unavailable(_) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) => return None,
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
            let fence = crate::gameplay_transport::character_gameplay_fence::current(
                self,
                command.game_session_id,
                false,
            )
            .await?;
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
            let state = match self
                    .root
                    .read_current_character_appearance_state(
                        self.character,
                        self.holder,
                        fence,
                        content.earned_grant_keys(),
                    )
                    .await
                {
                    Ok(state) => state,
                    Err(AppearanceWriteError::Unavailable(_) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) => return None,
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
        // A failed reconciliation cannot be classified as a pre-commit refusal.
        match self
            .root
            .reconcile_character_appearance(self.character, request.occurrence)
            .await
        {
            Ok(Some(receipt)) => {
                let outcome = receipt.matches_request(&fence, &request, sex).then_some(
                    wire::ChangeResult::Committed(receipt.committed_character_revision.get()),
                );
                if matches!(outcome, Some(wire::ChangeResult::Committed(_))) {
                    self.refresh_riding(actor, command).await?;
                }
                if outcome.is_some() {
                    self.states.appearance_commands.settle(command.game_session_id, command.command_id);
                }
                return outcome;
            }
            Ok(None) => {}
            Err(_) => return None,
        }
        use crate::durability::DurabilityError::{CommitOutcomeUnknown, CommitTransactionTimeout};
        let mut can_recover_commit = true;
        let outcome = loop {
            {
                let runtime = self.runtime.lock().await;
                if !current_runtime(&runtime, actor, command.game_session_id, &fence, &content) {
                    if !can_recover_commit {
                        return None;
                    }
                    self.states
                        .appearance_commands
                        .settle(command.game_session_id, command.command_id);
                    return Some(wire::ChangeResult::Rejected);
                }
            }
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let outcome = slot
                .commit_appearance(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    AppearanceValidationContext {
                        sex,
                        content: content.clone(),
                        content_revision: content.content_revision().to_owned(),
                    },
                )
                .await;
            drop(slot);
            if can_recover_commit
                && matches!(
                    outcome,
                    Err(AppearanceWriteError::Unavailable(
                        CommitOutcomeUnknown | CommitTransactionTimeout
                    ))
                )
            {
                // The writer checks the exact occurrence receipt before applying the original
                // fence, so a retired holder's commit can be replayed without a second write.
                can_recover_commit = false;
                self.root.await_ready().await.ok()?;
            } else {
                break outcome;
            }
        };
        let result = match outcome {
            Ok(
                AppearanceChangeOutcome::Committed(receipt)
                | AppearanceChangeOutcome::AlreadyCommitted(receipt),
            ) => Some(wire::ChangeResult::Committed(
                receipt.committed_character_revision.get(),
            )),
            Err(AppearanceWriteError::Unavailable(_)) => None,
            Err(AppearanceWriteError::Fence(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(_),
            )) => None,
            Err(_) => Some(wire::ChangeResult::Rejected),
        };
        if matches!(result, Some(wire::ChangeResult::Committed(_))) {
            self.refresh_riding(actor, command).await?;
        }
        if result.is_some() {
            self.states.appearance_commands.settle(command.game_session_id, command.command_id);
        }
        result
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
        fn mount(&self, _actor: crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _riding: bool) -> impl std::future::Future<Output=Option<bool>> { async { Some(false) } }
        fn appearance_available(&self) -> bool { false }
        fn appearance_observation(&self, _actor: crate::foundation::ExactActorRef, _session: crate::foundation::GameSessionId, _entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { async { None } }
        fn appearance_observation_projected(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, _empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Option<$crate::gameplay_transport::appearance_change::observation::Observation>> { self.appearance_observation(actor, session, entities) }
        fn appearance_observation_projected_result(&self, actor: crate::foundation::ExactActorRef, session: crate::foundation::GameSessionId, empty_outfit: bool, entities: Vec<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>) -> impl std::future::Future<Output=Result<$crate::gameplay_transport::appearance_change::observation::Observation, $crate::gameplay_transport::appearance_change::observation::ObservationError>> { async move { self.appearance_observation_projected(actor, session, empty_outfit, entities).await.ok_or($crate::gameplay_transport::appearance_change::observation::ObservationError::Unavailable) } }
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
        ) -> Option<bool> {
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
