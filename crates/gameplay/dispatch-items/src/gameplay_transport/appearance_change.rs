//! Native appearance commands. Retained intents never rebase at a newer Character root.

pub mod familiar;
pub mod observation;
pub mod offer;

use crate::domain::appearance::AppearanceContent;
use crate::durability::character_appearance::{
    AppearanceChangeOutcome, AppearanceValidationContext, AppearanceWriteError,
};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::{
    PreparedChange, catalogue, command_replay, current_runtime,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, UseCommand};
use oteryn_protocol_oteryn::appearance as wire;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static MOUNT_RUNTIME_TURN: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// A read that set nothing: a busy or cancelled one repeats the command within its window.
fn unread(error: crate::durability::DurabilityError) -> RefusalDetail {
    oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout(
        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(
            error,
        ),
    );
    RefusalDetail::Unavailable
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn set_mount(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        riding: bool,
    ) -> Result<(), RefusalDetail> {
        if !riding {
            return self.dismount(actor, command).await;
        }
        let session = command.game_session_id;
        let fence = oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once(self, session, false)
            .await
            .map_err(|error| match error {
                crate::durability::DurabilityError::CommitRejected => RefusalDetail::AuthorityChanged,
                error => unread(error),
            })?
            .filter(|fence| command.item_fence == Some(fence.item_fence()))
            .ok_or(RefusalDetail::AuthorityChanged)?;
        let (_, content) = self
            .appearance_context()
            .ok_or(RefusalDetail::Unavailable)?;
        let state = crate::gameplay_transport::appearance_change::observation::house::read_state(
            self,
            fence,
            content.earned_grant_keys(),
        )
        .await
        .map_err(|error| match error {
            observation::ReadFailure::Durable(error) => unread(error),
            // Another write moved the Character between the two reads: read both again.
            observation::ReadFailure::Changed { .. } => {
                unread(crate::durability::DurabilityError::RootNotReady)
            }
            observation::ReadFailure::RespawnPending => RefusalDetail::Unavailable,
        })?
        .ok_or(RefusalDetail::Unavailable)?;
        let (base, _) = catalogue::base(&content, &state);
        let permanent = base
            .mount_key
            .as_deref()
            .and_then(|key| content.mount_metadata(key));
        let rental = if permanent.is_none() {
            self.rented_mount(fence, &content).await.map_err(unread)?
        } else {
            None
        };
        let selected_mount = match (permanent, rental) {
            (Some((look, bonus, _)), _) | (None, Some((look, bonus, _))) => Ok((look, bonus)),
            (None, None) if base.mount_key.is_some() => Err(RefusalDetail::Unavailable),
            (None, None) => Err(RefusalDetail::NoUsableMount),
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(turn) = MOUNT_RUNTIME_TURN.try_with(std::sync::Arc::clone) {
            let (reached, proceed) = &*turn;
            reached.notify_one();
            proceed.notified().await;
        }
        let mut runtime = self.runtime.lock().await;
        if runtime.content_pin().server_artifact_digest() != content.source_digest() {
            return Err(RefusalDetail::Unavailable);
        }
        let in_house = observation::house::names_house(&runtime, &fence);
        let control = if in_house {
            runtime.house_player_control_facts(actor, session)
        } else {
            runtime.player_control_facts(actor, session)
        }
        .map_err(|_| RefusalDetail::AuthorityChanged)?;
        if control.control_loss.is_some() {
            // Control loss fences writes but keeps the same bound player for grace.
            let lease_matches = |lease: crate::foundation::CharacterLease| {
                lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
            };
            let same_custody = if in_house {
                runtime
                    .house_actor_state(actor, session)
                    .is_ok_and(|state| {
                        state.scope == fence.runtime_scope
                            && state.generation == fence.scope_ownership_generation
                            && lease_matches(state.lease)
                    })
            } else {
                fence.runtime_scope == runtime.binding().runtime_scope()
                    && fence.scope_ownership_generation == runtime.binding().scope_generation()
                    && runtime
                        .present_player_lease(actor)
                        .is_ok_and(|(current, lease)| current == session && lease_matches(lease))
            };
            return Err(if same_custody {
                RefusalDetail::NoPlayerControl
            } else {
                RefusalDetail::AuthorityChanged
            });
        }
        if !crate::gameplay_transport::appearance_change::observation::house::current_runtime_for_read(&runtime, actor, session, &fence, &content) {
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
        if in_house {
            runtime.set_house_riding(actor, session, mount, bonus)
        } else {
            runtime.set_riding(actor, session, mount, bonus)
        }
        .map_err(|_| RefusalDetail::AuthorityChanged)
    }

    /// Leaves the mount. Riding is not stored and no stored row decides whether it may end, so the
    /// fence of the session is compared with what the Channel holds and the database is not asked.
    async fn dismount(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<(), RefusalDetail> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)
            .ok_or(RefusalDetail::AuthorityChanged)?;
        let (_, content) = self
            .appearance_context()
            .ok_or(RefusalDetail::Unavailable)?;
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(turn) = MOUNT_RUNTIME_TURN.try_with(std::sync::Arc::clone) {
            let (reached, proceed) = &*turn;
            reached.notify_one();
            proceed.notified().await;
        }
        let (mut runtime, states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        if runtime.content_pin().server_artifact_digest() != content.source_digest() {
            return Err(RefusalDetail::Unavailable);
        }
        let lease_matches = |lease: crate::foundation::CharacterLease| {
            lease.generation() == fence.character_lease_generation
                && lease.character_id().as_bytes() == fence.character_id.as_bytes()
        };
        let in_house = matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) && fence.runtime_scope != runtime.binding().runtime_scope();
        let (control, same_custody) = if in_house {
            let same_custody = runtime
                .house_actor_state(actor, session)
                .is_ok_and(|state| {
                    state.scope == fence.runtime_scope
                        && state.generation == fence.scope_ownership_generation
                        && lease_matches(state.lease)
                });
            (
                runtime.house_player_control_facts(actor, session),
                same_custody,
            )
        } else {
            let same_custody = fence.runtime_scope == runtime.binding().runtime_scope()
                && fence.scope_ownership_generation == runtime.binding().scope_generation()
                && runtime
                    .present_player_lease(actor)
                    .is_ok_and(|(current, lease)| current == session && lease_matches(lease));
            (runtime.player_control_facts(actor, session), same_custody)
        };
        let control = control.map_err(|_| RefusalDetail::AuthorityChanged)?;
        if !same_custody {
            return Err(RefusalDetail::AuthorityChanged);
        }
        // Control loss fences writes but keeps the same bound player for grace.
        if control.control_loss.is_some() {
            return Err(RefusalDetail::NoPlayerControl);
        }
        // The connection of the command must still be the one that plays the session.
        if runtime.owner_fence().is_err()
            || !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
            || (!in_house
                && !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(lease_matches))
        {
            return Err(RefusalDetail::AuthorityChanged);
        }
        if in_house {
            runtime.set_house_riding(actor, session, 0, 0)
        } else {
            runtime.set_riding(actor, session, 0, 0)
        }
        .map_err(|_| RefusalDetail::AuthorityChanged)
    }

    pub async fn refresh_riding(&self, actor: ExactActorRef, command: UseCommand) -> Option<()> {
        let retry = AdmissionRetryBudget::for_command(self.root);
        loop {
            if self.refresh_riding_once(actor, command).await.is_some() {
                return Some(());
            }
            if !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                return None;
            }
        }
    }

    pub async fn refresh_riding_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<()> {
        let riding = self
            .runtime
            .lock()
            .await
            .actor_motion(actor)
            .is_some_and(|motion| motion.2 != 0);
        if !riding {
            return Some(());
        }
        let mount = self.current_mount(actor, command.game_session_id).await?;
        let fence =
            oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(
                self,
                command.game_session_id,
                false,
            )
            .await?;
        // The change is already stored: this follow-up repeats its own busy reads.
        oteryn_gameplay_dispatch_core::gameplay_transport::without_command_parking(self.set_mount(
            actor,
            UseCommand {
                item_fence: Some(fence.item_fence()),
                ..command
            },
            mount != 0,
        ))
        .await
        .ok()
    }

    pub async fn change_appearance(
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
                    oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Appearance(admitted),
                )
                .is_none()
        {
            return Some(wire::ChangeResult::Rejected);
        }
        match self.root.reconcile_character_appearance_request(
            self.character,
            admitted.character_id,
            crate::domain::CharacterRevision::new(change.expected_root_revision).ok()?,
            request,
        ).await {
            Ok(Some(receipt)) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_committed();
                self.refresh_riding(actor, command).await?;
                self.states.appearance_commands.settle_projection(command.game_session_id, command.command_id);
                self.states.appearance_commands.settle(command.game_session_id, command.command_id);
                return Some(wire::ChangeResult::Committed(receipt.committed_character_revision.get()));
            },
            Ok(None) => {},
            Err(AppearanceWriteError::Unavailable(error) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(error))) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_cancelled_preparation(&error);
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
            let fence = match oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once(
                self, command.game_session_id, false,
            ).await {
                Ok(Some(fence)) => fence,
                Ok(None) => return Some(wire::ChangeResult::Rejected),
                Err(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_cancelled_preparation(&error);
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
                    Err(AppearanceWriteError::Unavailable(error) | AppearanceWriteError::Fence(crate::durability::character_progression::CharacterProgressionError::Unavailable(error))) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_cancelled_preparation(&error);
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
            self.states
                .appearance_commands
                .settle(command.game_session_id, command.command_id);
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
                if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(&error) {
                    None
                } else {
                    Some(wire::ChangeResult::Rejected)
                }
            }
            Err(AppearanceWriteError::Fence(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(_),
            )) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
                Some(wire::ChangeResult::Rejected)
            }
            Err(_) => Some(wire::ChangeResult::Rejected),
        };
        if matches!(result, Some(wire::ChangeResult::Committed(_))) {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_committed();
            self.refresh_riding(actor, command).await?;
            self.states
                .appearance_commands
                .settle_projection(command.game_session_id, command.command_id);
        }
        if result.is_some() {
            self.states
                .appearance_commands
                .settle(command.game_session_id, command.command_id);
        }
        result
    }

    pub async fn refresh_recovered_appearance(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        actor: ExactActorRef,
    ) {
        let session = admitted.game_session_id;
        let command = self
            .states
            .appearance_commands
            .1
            .lock()
            .ok()
            .and_then(|projections| projections.get(&session).copied());
        if let Some(command_id) = command {
            let command = UseCommand {
                game_session_id: session,
                command_id,
                item_fence: admitted.item_fence,
            };
            if self.refresh_riding(actor, command).await.is_some() {
                self.states
                    .appearance_commands
                    .settle_projection(session, command_id);
            }
        }
    }
}
