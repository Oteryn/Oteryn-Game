//! The identity of one cast that reads and writes nothing stored.
//!
//! A preparation compares its command, Character and scope with the authority it is given. A
//! cast from the memory of the Channel has no transaction, so it gets this one. Its transaction
//! identity is empty, which no PostgreSQL transaction has: every reader and writer that checks
//! the authority refuses it.
use super::*;

impl SpellItemAuthority {
    /// For a cast the Channel answers from memory. `None` when command and fence differ or no
    /// Content is named.
    pub fn without_transaction(
        root: &DurabilityRoot,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        compatible_content_digest: [u8; 32],
    ) -> Option<Self> {
        if command.game_session_id() != fence.game_session_id
            || compatible_content_digest == [0; 32]
        {
            return None;
        }
        Some(Self::bound(
            root,
            fence,
            command,
            compatible_content_digest,
            String::new(),
        ))
    }

    pub(super) fn bound(
        root: &DurabilityRoot,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        compatible_content_digest: [u8; 32],
        physical_transaction: String,
    ) -> Self {
        Self {
            root: root.clone(),
            due_read_only: false,
            physical_transaction,
            served_tiles: std::sync::Mutex::new(None),
            kept: std::sync::Mutex::default(),
            world: *fence.runtime_scope.world_id().as_bytes(),
            channel: match fence.runtime_scope {
                crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } => {
                    Some(*channel_id.as_bytes())
                }
                crate::foundation::RuntimeScopeRefV1::Instance { .. } => None,
            },
            character: *fence.character_id.as_bytes(),
            ownership_generation: fence.scope_ownership_generation.get(),
            command,
            compatible_content_digest,
            runtime_scope: fence.runtime_scope,
            character_lease_generation: fence.character_lease_generation,
            connection_generation: fence.connection_generation,
        }
    }
}
