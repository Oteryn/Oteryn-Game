//! Uses that the player was answered from memory (channel memory save design 8.3, step 2).
//!
//! They run the statements of `commit_item_use` and `commit_item_fluid` on the saver's
//! transaction. Every id, quantity and place was fixed when the player acted, and the writers
//! compare them with the locked rows as they always did.
use super::fluid::{ItemFluidRequest, write_fluid};
use super::*;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_queue::{
    QueuedFuture, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};

fn refused(error: ItemUseError) -> QueuedItemError {
    match error {
        ItemUseError::Unavailable(error) => QueuedItemError::Unavailable(error),
        ItemUseError::InvalidInput
        | ItemUseError::AuthorityRejected
        | ItemUseError::StaleState
        | ItemUseError::ConflictingCommand
        | ItemUseError::Cooldown => QueuedItemError::Refused,
    }
}

/// One plain food or potion.
#[derive(Debug)]
pub struct QueuedUse {
    request: ItemUseRequest,
    equipped: bool,
}

impl QueuedUse {
    /// `None` when the result of this use is only known after its transaction, or when the
    /// request is malformed. Such a use is committed before the player is answered.
    #[must_use]
    pub fn new(request: ItemUseRequest, equipped: bool) -> Option<Self> {
        let known = matches!(request.kind, ItemUseKind::Food | ItemUseKind::Potion)
            && oteryn_gameplay_progression::condition_potions::ConditionPotion::from_key(
                &request.source_definition.production_key,
            )
            .is_none()
            && request.validate().is_ok();
        known.then_some(Self { request, equipped })
    }

    /// The items that a later action may depend on.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        let flask = match &self.request.flask {
            ItemUseFlaskPlan::Stack {
                item_instance_id, ..
            }
            | ItemUseFlaskPlan::New {
                item_instance_id, ..
            } => Some(*item_instance_id),
            ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
        };
        std::iter::once(self.request.source_item_instance_id)
            .chain(flask)
            .collect()
    }
}

impl QueuedItemWrite for QueuedUse {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            let sent = SentUse {
                recovery: &context.recovery,
                node: &context.node,
                fence: &context.fence,
                request: &self.request,
                wire: &[],
                equipped: self.equipped,
                source_target: None,
            };
            match write_use_in_transaction(tx, sent, None).await? {
                Ok(ItemUseOutcome::Written { .. } | ItemUseOutcome::AlreadyCommitted { .. }) => {}
                Err(DromeCubeError::ItemUse(error)) => return Err(refused(error)),
                Err(DromeCubeError::Capacity) => return Err(QueuedItemError::Refused),
            }
            // The Tibiadrome keeps the potion, but memory already shows it as used. No caller
            // may queue a potion there; one that does is refused and not half applied.
            if self.request.kind == ItemUseKind::Potion
                && tibiadrome::replay(tx, &context.fence, &self.request, self.equipped)
                    .await
                    .map_err(refused)?
                    .is_some()
            {
                return Err(QueuedItemError::Refused);
            }
            Ok(())
        })
    }
}

/// One drink from, or one pour between, carried vessels. A splash on the ground takes its times
/// from the database and is not queued.
#[derive(Debug)]
pub struct QueuedFluid {
    /// The fence of the action itself. The receipt stores it, so that a repeated command proves
    /// itself after a reconnect too.
    original: CurrentCharacterItemFence,
    request: ItemFluidRequest,
    wire: Vec<u8>,
}

impl QueuedFluid {
    #[must_use]
    pub fn new(
        original: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        wire: Vec<u8>,
    ) -> Option<Self> {
        request.validate().is_ok().then_some(Self {
            original,
            request,
            wire,
        })
    }

    /// The vessels that a later action may depend on.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        self.request
            .changes()
            .map(|change| change.item_instance_id)
            .collect()
    }
}

impl QueuedItemWrite for QueuedFluid {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            match assert_item_only_fence(tx, &context.fence, &context.node).await? {
                Ok(_) => {}
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
                Err(_) => return Err(QueuedItemError::Refused),
            }
            write_fluid(tx, &self.original, &self.request, None, &self.wire)
                .await
                .map(|_| ())
                .map_err(refused)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "r1".into(),
        }
    }

    fn id(last: u8) -> [u8; 16] {
        let mut id = [0; 16];
        id[0] = 1;
        id[6] = 0x70;
        id[8] = 0x80;
        id[15] = last;
        id
    }

    fn request(kind: ItemUseKind, flask: ItemUseFlaskPlan) -> ItemUseRequest {
        ItemUseRequest {
            kind,
            command_id: 1,
            content_revision: "c".into(),
            ruleset_revision: "r".into(),
            sim_revision: "s".into(),
            transaction_id: id(1),
            event_id: id(2),
            occurred_at_unix_ms: 1,
            server_build_id: "build".into(),
            source_item_instance_id: id(3),
            source_definition: definition("oteryn:item.potion"),
            source_quantity_before: 10,
            flask,
        }
    }

    #[test]
    fn a_potion_touches_its_stack_and_its_flask() {
        let flask = ItemUseFlaskPlan::New {
            item_instance_id: id(4),
            definition: definition("oteryn:item.flask"),
            placement_ordinal: 7,
        };
        let queued = QueuedUse::new(request(ItemUseKind::Potion, flask), false);
        assert_eq!(queued.map(|use_| use_.touches()), Some(vec![id(3), id(4)]));
    }

    #[test]
    fn a_use_decided_by_its_transaction_is_not_queued() {
        for kind in [
            ItemUseKind::Concoction,
            ItemUseKind::PromotionScroll,
            ItemUseKind::TempleScroll,
            ItemUseKind::MountTaming,
        ] {
            assert!(QueuedUse::new(request(kind, ItemUseFlaskPlan::None), false).is_none());
        }
        let mut malformed = request(ItemUseKind::Food, ItemUseFlaskPlan::None);
        malformed.source_quantity_before = 0;
        assert!(QueuedUse::new(malformed, false).is_none());
    }
}
