//! What an observer sees of the requested players.
pub mod command_replay;

use super::ConnectionIdentifiers;
use super::connection::UseCommand;
use super::*;
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::domain::appearance::AppearanceSelection;
use crate::domain::appearance::Sex;
use crate::durability::character_appearance::AppearanceChangeOccurrence;
use crate::durability::character_appearance::AppearanceChangeRequest;
use crate::durability::character_appearance::DurableAppearanceSelection;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_protocol_oteryn::appearance as wire;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Observation {
    pub catalogue: wire::Catalogue,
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
