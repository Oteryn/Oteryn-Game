#![allow(clippy::unwrap_used)]
use super::super::super::super::item_transfer::CharacterBackpack;
use super::*;
use crate::foundation::{
    ChannelId, CommandId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
    ScopeOwnershipGeneration, WorldId,
};

const BAG: [u8; 16] = [9; 16];
const BLANKS: [u8; 16] = [1; 16];
const NEWER_BLANKS: [u8; 16] = [2; 16];
const RUNES: [u8; 16] = [3; 16];
const MADE: [u8; 16] = [4; 16];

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

fn reference(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "r1".into(),
    }
}

fn definition(key: &str, stack_maximum: u32) -> QualifiedItemDefinition {
    QualifiedItemDefinition {
        definition: reference(key),
        content_generation_digest: [1; 32],
        materializable: true,
        movable: true,
        stack_maximum,
        container_capacity: (key == "bag").then_some(4),
        inventory_destination: true,
        ground_destination: true,
        decay: None,
        decay_chain: Vec::new(),
        field_class: SpellFieldClass::NotField,
    }
}

fn ground() -> GroundPlacement {
    GroundPlacement {
        spatial_position: vec![0; 10],
        corpse_ref: Vec::new(),
        map_revision: "map".into(),
        content_revision: "content".into(),
        native_room_placement_context: vec![3; 32],
    }
}

fn item(item_instance_id: [u8; 16], key: &str, quantity: u32) -> InventoryItem {
    InventoryItem {
        item_instance_id,
        definition: reference(key),
        quantity,
    }
}

/// Two stacks of blank runes around 98 finished ones, in a backpack for four.
fn carried() -> ItemUseInventory {
    let entry = |item, placement_ordinal| BackpackEntry {
        item,
        placement_ordinal,
    };
    ItemUseInventory {
        content_revision: "content".into(),
        ruleset_revision: "ruleset".into(),
        equipment: Vec::new(),
        backpack: Some(CharacterBackpack {
            backpack: item(BAG, "bag", 1),
            entries: vec![
                entry(item(NEWER_BLANKS, "blank", 1), 7),
                entry(item(RUNES, "rune", 98), 6),
                entry(item(BLANKS, "blank", 5), 5),
            ],
            fluids: std::collections::BTreeMap::new(),
        }),
        nested: Vec::new(),
        keys: Vec::new(),
        fluids: std::collections::BTreeMap::new(),
        bound: std::collections::BTreeSet::new(),
        timed: Default::default(),
        torches: std::collections::BTreeMap::new(),
    }
}

fn grant(carried: &ItemUseInventory) -> CarriedGrant {
    CarriedGrant::new(carried, &definition("bag", 1), &ground()).unwrap()
}

/// `(item, quantity, place)` of the main backpack, as it is shown.
fn shown(carried: &ItemUseInventory) -> Vec<([u8; 16], u32, u64)> {
    let entries = &carried.backpack.as_ref().unwrap().entries;
    entries
        .iter()
        .map(|entry| {
            (
                entry.item.item_instance_id,
                entry.item.quantity,
                entry.placement_ordinal,
            )
        })
        .collect()
}

fn request(operations: Vec<SpellItemOperation>) -> SpellItemTransactionRequest {
    SpellItemTransactionRequest {
        swing_ordinal: None,
        command: CommandRef::new(fence().game_session_id, CommandId::new(5).unwrap()),
        spell: reference("spell"),
        catalog_digest: [1; 32],
        transaction_id: id(10),
        event_id: id(11),
        cost: CastCostBinding {
            vitals_revision_before: 9,
            vitals_revision_after: 10,
            mana_before: 100,
            mana_after: 80,
            soul_before: 5,
            soul_after: 4,
            cooldowns_before: Vec::new(),
            cooldowns_after: Vec::new(),
            caster_digest_before: [1; 32],
            caster_digest_after: [2; 32],
        },
        caster_origin: None,
        operations,
        companion: None,
        direct_companion: None,
    }
}

fn minted(item_instance_id: [u8; 16], quantity: u32, reaches_ground: bool) -> SpellItemOperation {
    SpellItemOperation::MintInventory {
        item_instance_id,
        definition: definition("rune", 100),
        quantity,
        backpack: definition("bag", 1),
        overflow_placement: ground(),
        allow_ground_overflow: reaches_ground,
    }
}

#[test]
fn the_newest_blank_pays_and_the_made_runes_fill_the_stack_first() {
    let mut grant = grant(&carried());
    let blank = definition("blank", 100);
    let rune = definition("rune", 100);
    let used = grant.consume(&blank, &[]).unwrap();
    assert_eq!(used.item_instance_id, NEWER_BLANKS);
    assert_eq!((used.quantity_before, used.quantity_after), (1, 0));
    let (merged, left) = grant.merge(&rune, 3).unwrap();
    assert_eq!(left, 1);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].item_instance_id, RUNES);
    assert_eq!(
        (merged[0].quantity_before, merged[0].quantity_after),
        (98, 100)
    );
    grant.mint(MADE, &rune, left).unwrap();
    assert_eq!(grant.changed(), [NEWER_BLANKS, RUNES, MADE]);
    // The place of the used stack is free again, so the new one takes the next number after the
    // rest.
    assert_eq!(
        shown(&grant.after),
        [(MADE, 1, 7), (RUNES, 100, 6), (BLANKS, 5, 5)]
    );
    assert_eq!(grant.placed, [(MADE, 7)]);
}

#[test]
fn a_reagent_that_is_worn_or_in_use_or_absent_is_left_to_the_stored_cast() {
    let blank = definition("blank", 100);
    assert!(
        grant(&carried()).consume(&blank, &[NEWER_BLANKS]).is_none(),
        "the stack that the cast must take is in use"
    );
    assert!(
        grant(&carried())
            .consume(&definition("other", 100), &[])
            .is_none()
    );
    let mut worn = carried();
    worn.equipment.push(item([8; 16], "blank", 1));
    assert!(grant(&worn).consume(&blank, &[]).is_none());
}

#[test]
fn what_does_not_fit_or_decays_is_left_to_the_stored_cast() {
    let single = definition("meat", 1);
    let mut full = grant(&carried());
    assert_eq!(full.merge(&single, 2).unwrap().1, 2);
    assert!(full.mint(MADE, &single, 1).is_some());
    assert!(full.mint([5; 16], &single, 1).is_none(), "four entries");

    let mut decaying = definition("rune", 100);
    decaying.decay = Some(QualifiedItemDecay {
        duration_millis: 1000,
        target: None,
    });
    assert!(grant(&carried()).merge(&decaying, 1).is_none());
    let mut field = definition("rune", 100);
    field.field_class = SpellFieldClass::Field;
    assert!(grant(&carried()).merge(&field, 1).is_none());
    assert!(
        CarriedGrant::new(&carried(), &definition("other", 1), &ground()).is_none(),
        "another main backpack"
    );
}

#[test]
fn only_the_planned_cast_becomes_an_entry() {
    let planned = || {
        let mut grant = grant(&carried());
        grant.mint(MADE, &definition("rune", 100), 1).unwrap();
        grant
    };
    let named = |grant: &CarriedGrant, request: &SpellItemTransactionRequest| {
        request
            .operations
            .iter()
            .map(granted_item)
            .collect::<Option<Vec<_>>>()
            == Some(grant.changed().to_vec())
    };
    assert!(named(&planned(), &request(vec![minted(MADE, 1, false)])));
    assert!(!named(
        &planned(),
        &request(vec![minted([5; 16], 1, false)])
    ));
    assert!(
        !named(&planned(), &request(vec![minted(MADE, 1, true)])),
        "a new item that may fall on the ground"
    );
}
