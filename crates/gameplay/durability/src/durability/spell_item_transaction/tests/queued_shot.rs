#![allow(clippy::unwrap_used)]
use super::super::super::item_queue::GroupKeys;
use super::*;
use crate::foundation::{
    ChannelId, CommandId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
    ScopeOwnershipGeneration, WorldId,
};

const ARROWS: [u8; 16] = [8; 16];
const QUIVER: [u8; 16] = [9; 16];

fn id(last: u8) -> [u8; 16] {
    let mut id = [0; 16];
    id[0] = 1;
    id[6] = 0x70;
    id[8] = 0x80;
    id[15] = last;
    id
}

fn fence() -> CurrentCharacterItemFence {
    CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(4)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::Channel {
            world_id: WorldId::decode(&id(1)).unwrap(),
            channel_id: ChannelId::decode(&id(2)).unwrap(),
        },
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    }
}

/// A shot of the held command that takes `taken` units of ten arrows out of `custody`.
fn shot(custody: InventoryCustody, taken: u32) -> SpellItemTransactionRequest {
    let definition = |key: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "r1".into(),
    };
    SpellItemTransactionRequest {
        swing_ordinal: Some(7),
        command: CommandRef::new(fence().game_session_id, CommandId::new(5).unwrap()),
        spell: definition("oteryn:item.bow"),
        catalog_digest: [1; 32],
        transaction_id: id(10),
        event_id: id(11),
        cost: CastCostBinding {
            vitals_revision_before: 9,
            vitals_revision_after: 10,
            mana_before: 100,
            mana_after: 100,
            soul_before: 5,
            soul_after: 5,
            cooldowns_before: Vec::new(),
            cooldowns_after: Vec::new(),
            caster_digest_before: [1; 32],
            caster_digest_after: [2; 32],
        },
        caster_origin: None,
        operations: vec![SpellItemOperation::ConsumeInventory(
            DurableInventoryConsumption {
                item_instance_id: ARROWS,
                definition: QualifiedItemDefinition {
                    definition: definition("oteryn:item.arrow"),
                    content_generation_digest: [1; 32],
                    materializable: true,
                    movable: true,
                    stack_maximum: 100,
                    container_capacity: None,
                    inventory_destination: true,
                    ground_destination: true,
                    decay: None,
                    decay_chain: Vec::new(),
                    field_class: SpellFieldClass::NotField,
                },
                state_revision: 4,
                quantity_before: 10,
                quantity_after: 10 - taken,
                custody,
                caster_ground: GroundPlacement {
                    spatial_position: vec![0; 10],
                    corpse_ref: Vec::new(),
                    map_revision: "map".into(),
                    content_revision: "content".into(),
                    native_room_placement_context: vec![3; 32],
                },
            },
        )],
        companion: None,
        direct_companion: None,
    }
}

const IN_QUIVER: InventoryCustody = InventoryCustody::Container {
    parent: QUIVER,
    ordinal: 3,
};

#[test]
fn only_one_unit_of_a_contained_stack_is_queued() {
    let unit = |request: &SpellItemTransactionRequest| quiver_unit(request, &fence());
    assert_eq!(unit(&shot(IN_QUIVER, 1)), Some((ARROWS, QUIVER)));
    assert_eq!(unit(&shot(IN_QUIVER, 2)), None);
    let thrown = InventoryCustody::Equipment {
        slot: 5,
        equipment_revision: 1,
    };
    assert_eq!(unit(&shot(thrown, 1)), None, "a worn item is paid first");
    let mut spell = shot(IN_QUIVER, 1);
    spell.swing_ordinal = None;
    assert_eq!(unit(&spell), None, "a cast is no shot");
    let mut free = shot(IN_QUIVER, 1);
    free.operations.clear();
    assert_eq!(unit(&free), None);
}

#[test]
fn a_shot_of_another_session_is_not_queued() {
    let mut fence = fence();
    fence.game_session_id = GameSessionId::decode(&id(40)).unwrap();
    assert_eq!(quiver_unit(&shot(IN_QUIVER, 1), &fence), None);
}

#[derive(Debug)]
struct NoStatements;

impl QueuedItemWrite for NoStatements {
    fn write<'t>(
        &'t self,
        _: &'t mut Type2Transaction<'_>,
        _: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(std::future::ready(Err(QueuedItemError::Refused)))
    }
}

/// The receipt guard proves one change of an item for each transaction. The quiver is no change.
#[test]
fn shots_of_two_stacks_share_a_save_and_two_of_one_stack_do_not() {
    let entry = |stack| {
        QueuedItem::new(id(1), &fence(), vec![stack, QUIVER], Arc::new(NoStatements))
            .changing_only(vec![stack])
    };
    let mut group = GroupKeys::default();
    assert!(group.add(&entry(ARROWS)));
    assert!(group.add(&entry([7; 16])));
    assert!(!group.add(&entry(ARROWS)));
}
