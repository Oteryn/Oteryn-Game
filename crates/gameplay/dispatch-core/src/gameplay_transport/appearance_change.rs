//! What an observer sees of the requested players.
pub mod catalogue;
pub mod command_replay;
pub mod familiar;

use super::connection::UseCommand;
use super::*;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::AppearanceContent;
use crate::domain::appearance::AppearanceSelection;
use crate::domain::appearance::Sex;
use crate::durability::character_appearance::AppearanceChangeOccurrence;
use crate::durability::character_appearance::AppearanceChangeRequest;
use crate::durability::character_appearance::CurrentCharacterAppearance;
use crate::durability::character_appearance::DurableAppearanceSelection;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_protocol_oteryn::appearance as wire;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Observation {
    pub catalogue: wire::Catalogue,
    /// The revision of the content that `catalogue` was built from.
    pub content_revision: String,
    pub bindings: Vec<wire::Binding>,
    /// Requested entities deliberately omitted while their appearance is unobservable.
    pub skipped: Vec<wire::EntityRef>,
}

pub struct PreparedChange {
    pub command: u64,
    pub change: wire::Change,
    pub fence: CurrentCharacterGameplayFence,
    pub request: AppearanceChangeRequest,
    pub sex: Sex,
    pub content: NativeCosmeticsView,
}

#[derive(Default)]
pub struct AppearanceCommands(
    pub std::sync::Mutex<BTreeMap<GameSessionId, PreparedChange>>,
    pub std::sync::Mutex<BTreeMap<GameSessionId, u64>>,
);

impl AppearanceCommands {
    #[cfg(any(test, feature = "test-support"))]
    pub fn prepared_for_test(&self, session: GameSessionId) -> bool {
        self.0
            .lock()
            .is_ok_and(|commands| commands.contains_key(&session))
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.remove(&session);
        }
        self.settle_projection(session, u64::MAX);
    }

    pub fn remember_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock() {
            projections
                .entry(session)
                .and_modify(|pending| *pending = (*pending).max(command))
                .or_insert(command);
        }
    }

    pub fn settle_projection(&self, session: GameSessionId, command: u64) {
        if let Ok(mut projections) = self.1.lock()
            && projections
                .get(&session)
                .is_some_and(|pending| *pending <= command)
        {
            projections.remove(&session);
        }
    }

    pub fn settle(&self, session: GameSessionId, command: u64) {
        if let Ok(mut commands) = self.0.lock()
            && commands
                .get(&session)
                .is_some_and(|pending| pending.command == command)
        {
            commands.remove(&session);
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn recover_appearance_command(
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
        let result = self
            .root
            .reconcile_character_appearance_request(
                self.character,
                fence.character_id,
                crate::domain::CharacterRevision::new(change.expected_root_revision).ok()?,
                request,
            )
            .await
            .ok()?;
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
}

pub fn selection(selection: &wire::Selection) -> AppearanceSelection<String> {
    AppearanceSelection {
        outfit_key: selection.outfit_key.clone(),
        colours: selection.colours,
        addons: selection.addons,
        mount_key: selection.mount_key.clone(),
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn rented_mount(
        &self,
        fence: CurrentCharacterGameplayFence,
        content: &NativeCosmeticsView,
    ) -> Result<Option<(u32, u16, std::time::Instant)>, crate::durability::DurabilityError> {
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(None);
        }
        // Anchor the local deadline before the durable read so latency cannot extend a lease.
        let observed = std::time::Instant::now();
        let rental = self
            .root
            .station_horse_rental(self.character, self.holder, fence)
            .await?;
        Ok(rental.and_then(|(variant, seconds)| {
            let key = oteryn_gameplay_quests::quest::authored_bindings::HORSE_RENTAL_MOUNTS
                .get(usize::from(variant))?;
            let (mount, bonus, _) = content.mount_metadata(key)?;
            Some((
                mount,
                bonus,
                observed.checked_add(std::time::Duration::from_secs(seconds))?,
            ))
        }))
    }

    pub fn appearance_context(&self) -> Option<(wire::Context, NativeCosmeticsView)> {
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
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn current_mount(&self, actor: ExactActorRef, session: GameSessionId) -> Option<u32> {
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
        let permanent = base
            .mount_key
            .as_deref()
            .and_then(|key| content.mount_metadata(key));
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
}

pub fn current_runtime(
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
