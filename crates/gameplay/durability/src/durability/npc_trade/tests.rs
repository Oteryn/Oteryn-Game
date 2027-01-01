#![allow(clippy::expect_used, clippy::unwrap_used)]
use super::*;
use crate::durability::item_transfer::ItemStackClass;
use crate::foundation::{CommandId, GameSessionId};

fn id(tag: u8) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[5] = 1;
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[15] = tag;
    bytes
}

fn definition(family: &str, key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: family.into(),
        production_key: key.into(),
        revision_ref: "oteryn:rev.1".into(),
    }
}

pub(super) fn coin(coin: Coin) -> TypedDefinitionRef {
    definition(COIN_DEFINITION_FAMILY, coin.production_key())
}

fn facts(definition: TypedDefinitionRef, stack: ItemStackClass) -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        weight: None,
        definition,
        stack,
        container_capacity: None,
        container_slot_equip_pattern: false,
    }
}

fn sword() -> TypedDefinitionRef {
    definition("Item", "oteryn:item.tibia.i3264")
}

pub(super) fn request(side: NpcTradeSide, quantity: u32, unit_price: u64) -> NpcTradeRequest {
    NpcTradeRequest {
        shopping_bag: None,
        include_equipped: false,
        fluid_subtype: None,
        full_charges: None,
        cause: NpcTradeCause {
            npc_key: "oteryn:npc.tibia.sam".into(),
            catalogue_revision: 1,
            offer_index: 0,
            side,
            occurrence: id(70),
        },
        command: CommandRef::new(
            GameSessionId::decode(&id(50)).expect("session"),
            CommandId::new(9).expect("command"),
        ),
        quantity,
        unit_price,
        offer_count: 1,
        item: facts(
            sword(),
            ItemStackClass::Stackable {
                proven_maximum: None,
            },
        ),
        transaction_id: id(80),
        event_id: id(81),
        occurred_at_unix_ms: 1_790_000_000_000,
        output_item_instance_ids: [id(90), id(91), id(92)],
        coins: NpcTradeCoins {
            gold: coin(Coin::Gold),
            platinum: coin(Coin::Platinum),
            crystal: coin(Coin::Crystal),
        },
        backpack: ItemDefinitionFacts {
            weight: None,
            container_capacity: Some(20),
            ..facts(
                definition("Item", "oteryn:item.tibia.i2854"),
                ItemStackClass::NonStackable,
            )
        },
    }
}

pub(super) fn entry(tag: u8, ordinal: u64, definition: TypedDefinitionRef, quantity: u32) -> Entry {
    Entry {
        item_instance_id: id(tag),
        placement_ordinal: ordinal,
        definition,
        quantity,
        live: true,
        not_default: false,
    }
}

/// The priced (non-sell-all) shape of a request.
fn priced(request: &NpcTradeRequest) -> Result<(u64, u32)> {
    validate(request, false).map(|priced| priced.expect("a priced trade"))
}

#[test]
fn pick_exchange_fixed_recipe_and_audit_refuse_other_sources() {
    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = "oteryn:npc.al_dee".into();
    value.item = facts(
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i3456".into(),
            revision_ref: "definition-r1".into(),
        },
        ItemStackClass::NonStackable,
    );
    assert_eq!(priced(&value).unwrap(), (0, 1));
    let entries = [entry(10, 1, pick_exchange::input().clone(), 1)];
    let plan = pick_exchange::plan(&value, 1, &entries).unwrap();
    assert_eq!(plan.lines.len(), 2);
    assert_eq!(plan.lines[0].quantity_after, 0);
    assert_eq!(plan.lines[1].quantity_after, 1);
    let world = WorldId::decode(&id(1)).unwrap();
    let channel = crate::foundation::ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: crate::foundation::ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let message = trade_message(
        &fence,
        world,
        channel,
        &id(4),
        &value,
        (1, 0, false),
        (&plan, None, &Default::default(), None),
    );
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&message),
        Ok(())
    );
    let mut wrong_source = message.clone();
    wrong_source.lines[0]
        .before
        .as_mut()
        .unwrap()
        .definition
        .as_mut()
        .unwrap()
        .production_key = "oteryn:item.tibia.i3264".into();
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&wrong_source),
        Err(AuditError::InvalidInput)
    );
    let mut duplicate_output = message;
    duplicate_output
        .lines
        .push(duplicate_output.lines[1].clone());
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&duplicate_output),
        Err(AuditError::InvalidInput)
    );
    value.cause.npc_key = "oteryn:npc.sam".into();
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    assert!(matches!(
        pick_exchange::plan(&value, 1, &[]),
        Err(NpcTradeError::ItemNotFound)
    ));
}

#[test]
fn present_exchange_exact_recipe_empty_container_and_closed_audit() {
    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = EXCHANGES.seymour.into();
    value.item = facts(
        present_exchange::output().clone(),
        ItemStackClass::NonStackable,
    );
    assert_eq!(priced(&value).unwrap(), (0, 1));
    let mut entries = [entry(10, 1, present_exchange::input().clone(), 1)];
    let plan =
        pick_exchange::plan_with_input(&value, 1, &entries, present_exchange::input()).unwrap();
    assert_eq!(plan.lines.len(), 2);
    assert_eq!(plan.lines[0].quantity_after, 0);
    assert_eq!(plan.lines[1].quantity_after, 1);
    assert!(matches!(
        pick_exchange::plan_with_input(&value, 0, &entries, present_exchange::input()),
        Err(NpcTradeError::DoesNotFit)
    ));
    entries[0].not_default = true;
    assert!(matches!(
        pick_exchange::plan_with_input(&value, 1, &entries, present_exchange::input()),
        Err(NpcTradeError::ItemNotFound)
    ));
    let world = WorldId::decode(&id(1)).unwrap();
    let channel = crate::foundation::ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: crate::foundation::ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let message = trade_message(
        &fence,
        world,
        channel,
        &id(4),
        &value,
        (1, 0, false),
        (&plan, None, &Default::default(), None),
    );
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&message),
        Ok(())
    );
    let mut wrong_source = message.clone();
    wrong_source.lines[0]
        .before
        .as_mut()
        .unwrap()
        .definition
        .as_mut()
        .unwrap()
        .production_key = "oteryn:item.tibia.i3462".into();
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&wrong_source),
        Err(AuditError::InvalidInput)
    );
    let mut wrong_npc = message;
    wrong_npc.cause.as_mut().unwrap().npc_key = "oteryn:npc.al_dee".into();
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&wrong_npc),
        Err(AuditError::InvalidInput)
    );
    value.item.definition = pick_exchange::output().clone();
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    value.item.definition = present_exchange::output().clone();
    value.quantity = 2;
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    value.quantity = 1;
    assert!(matches!(
        validate(&value, true),
        Err(NpcTradeError::InvalidInput)
    ));
}

#[test]
fn obsidian_knife_two_inputs_partial_steel_and_closed_audit() {
    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = EXCHANGES.uzgod.into();
    value.item = facts(
        obsidian_knife::knife().clone(),
        ItemStackClass::NonStackable,
    );
    assert_eq!(priced(&value).unwrap(), (0, 1));
    let entries = [
        entry(12, 3, obsidian_knife::lance().clone(), 1),
        entry(11, 2, obsidian_knife::lance().clone(), 1),
        entry(10, 1, obsidian_knife::steel().clone(), 2),
    ];
    let plan = obsidian_knife::plan(&value, 3, &entries).unwrap();
    assert_eq!(plan.lines.len(), 3);
    assert_eq!(
        (
            plan.lines[0].item_instance_id,
            plan.lines[0].quantity_before,
            plan.lines[0].quantity_after
        ),
        (id(10), 2, 1)
    );
    assert_eq!(
        (
            plan.lines[1].item_instance_id,
            plan.lines[1].quantity_before,
            plan.lines[1].quantity_after
        ),
        (id(12), 1, 0)
    );
    assert_eq!(plan.lines[2].quantity_after, 1);
    assert!(matches!(
        obsidian_knife::plan(&value, 3, &entries[2..]),
        Err(NpcTradeError::ItemNotFound)
    ));
    let world = WorldId::decode(&id(1)).unwrap();
    let channel = crate::foundation::ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: crate::foundation::ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let message = trade_message(
        &fence,
        world,
        channel,
        &id(4),
        &value,
        (1, 0, false),
        (&plan, None, &Default::default(), None),
    );
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&message),
        Ok(())
    );
    let mut wrong_lance = message;
    wrong_lance.lines[1]
        .before
        .as_mut()
        .unwrap()
        .definition
        .as_mut()
        .unwrap()
        .production_key = "oteryn:item.tibia.i5889".into();
    assert_eq!(
        super::super::npc_trade_audit::check_npc_trade(&wrong_lance),
        Err(AuditError::InvalidInput)
    );
}

#[test]
fn a_sell_all_names_one_unit_of_a_count_one_sell_offer() {
    assert!(
        validate(&request(NpcTradeSide::Sell, 1, 99), true)
            .unwrap()
            .is_none()
    );
    let mut count = request(NpcTradeSide::Sell, 1, 1);
    count.offer_count = 2;
    for (name, value) in [
        ("a BUY", request(NpcTradeSide::Buy, 1, 1)),
        ("two units", request(NpcTradeSide::Sell, 2, 1)),
        ("a count of 2", count),
        (
            "a price above the SELL ceiling",
            request(
                NpcTradeSide::Sell,
                1,
                rules::NPC_TRADE_SELL_GOLD_UNITS_MAX + 1,
            ),
        ),
    ] {
        assert!(
            matches!(validate(&value, true), Err(NpcTradeError::InvalidInput)),
            "{name}"
        );
    }
}

/// A sell-all of 3 stacks (100, 100 and 7 units) at 99 each: every stack is one whole BURN, the
/// audited quantity is the 207 units and the binding differs from the trade's.
#[test]
fn a_sell_all_audits_every_burned_stack_and_its_units() {
    use crate::durability::npc_trade_audit::{check_npc_trade, decode_npc_trade_envelope};
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    };

    let world = WorldId::decode(&id(1)).unwrap();
    let channel = ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let value = request(NpcTradeSide::Sell, 1, 99);
    let entries = [
        entry(10, 5, sword(), 7),
        entry(11, 4, coin(Coin::Gold), 3),
        entry(12, 3, sword(), 100),
        entry(13, 1, sword(), 100),
    ];
    let (plan, total, units) = plan_sell_all(&value, 20, &entries, &entries).unwrap();
    assert_eq!((total, units), (20_493, 207));
    let message = trade_message(
        &fence,
        world,
        channel,
        &id(4),
        &value,
        (units, total, true),
        (&plan, None, &Default::default(), None),
    );
    assert!(message.sell_all);
    assert_eq!(message.quantity, 207);
    check_npc_trade(&message).unwrap();
    let wire = encode_npc_trade_event(
        NpcTradeEventIdentity {
            event_id: value.event_id,
            transaction_id: value.transaction_id,
            occurred_at_unix_ms: value.occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID,
        },
        message.clone(),
        Type2EventTuple::V2,
    )
    .unwrap();
    assert_eq!(decode_npc_trade_envelope(&wire).unwrap().1, message);
    assert_ne!(
        request_binding(&fence, world, &value, true),
        request_binding(&fence, world, &value, false)
    );
    // The same lines without the marker are a SELL of three stacks: refused.
    let mut unmarked = message;
    unmarked.sell_all = false;
    assert_eq!(check_npc_trade(&unmarked), Err(AuditError::InvalidInput));
}

#[test]
fn a_request_outside_its_shape_is_invalid() {
    assert_eq!(
        priced(&request(NpcTradeSide::Buy, 2, 50)).unwrap(),
        (100, 2)
    );
    let mut cases: Vec<(&str, NpcTradeRequest)> = vec![
        ("zero quantity", request(NpcTradeSide::Buy, 0, 50)),
        ("quantity 101", request(NpcTradeSide::Buy, 101, 1)),
        (
            "BUY above bank plus coin ceiling",
            request(NpcTradeSide::Buy, 1, NPC_TRADE_BUY_GOLD_UNITS_MAX + 1),
        ),
        (
            "SELL above 3 stacks",
            request(NpcTradeSide::Sell, 1, 1_010_000),
        ),
        ("price overflow", request(NpcTradeSide::Buy, 2, u64::MAX)),
    ];
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.output_item_instance_ids[2] = value.event_id;
    cases.push(("a repeated identity", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.item.definition = coin(Coin::Gold);
    cases.push(("a coin offer", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.coins.gold = coin(Coin::Platinum);
    cases.push(("a coin at another key", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.backpack.container_capacity = None;
    cases.push(("a backpack without capacity", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.cause.npc_key = String::new();
    cases.push(("an empty NPC key", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.occurred_at_unix_ms = 0;
    cases.push(("time 0", value));
    // The single-stack validator only; `validate_extended` admits several of them.
    let mut value = request(NpcTradeSide::Buy, 2, 1);
    value.item.stack = ItemStackClass::NonStackable;
    cases.push(("two of a non-stackable", value));
    let mut value = request(NpcTradeSide::Buy, 20, 1);
    value.offer_count = 6;
    cases.push(("more units than a stack", value));
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.item.stack = ItemStackClass::Unknown;
    cases.push(("an unknown stack class", value));
    for (name, value) in cases {
        assert!(
            matches!(priced(&value), Err(NpcTradeError::InvalidInput)),
            "{name}"
        );
    }
    let mut value = request(NpcTradeSide::Buy, 1, 1);
    value.item.stack = ItemStackClass::NonStackable;
    assert_eq!(priced(&value).unwrap(), (1, 1));
    // NPC-0 §5.3 and §5.4: a price of 0 is a valid trade on either side.
    for side in [NpcTradeSide::Buy, NpcTradeSide::Sell] {
        assert_eq!(priced(&request(side, 3, 0)).unwrap(), (0, 3));
    }
    let mut value = request(NpcTradeSide::Buy, 20, 1);
    value.offer_count = 5;
    assert_eq!(item_units(&value).unwrap(), 100);
}

/// Crystal 201189f8 npc_functions.cpp 636-676 creates one item for each unit bought, and
/// npc.cpp 613-725 takes the units of a sale item by item.
#[test]
fn several_items_that_do_not_stack_are_traded_one_line_each() {
    use crate::durability::npc_trade_audit::decode_npc_trade_envelope;
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    };

    let several = |side, quantity, price| {
        let mut value = request(side, quantity, price);
        value.item.stack = ItemStackClass::NonStackable;
        value
    };
    let extended = |value: &NpcTradeRequest| validate_extended(value, false);
    let buy = several(NpcTradeSide::Buy, 2, 10);
    let sell = several(NpcTradeSide::Sell, 2, 10);
    assert_eq!(extended(&buy).unwrap(), Some((20, 2)));
    assert_eq!(extended(&sell).unwrap(), Some((20, 2)));
    for side in [NpcTradeSide::Buy, NpcTradeSide::Sell] {
        // Every item of the trade has the one recorded state; an offer of several is not one item.
        let mut fluid = several(side, 2, 10);
        fluid.item.definition = definition("Item", "oteryn:item.tibia.i2880");
        fluid.fluid_subtype = Some(3);
        let mut charged = several(side, 2, 10);
        charged.full_charges = Some(500);
        for value in [&fluid, &charged] {
            assert_eq!(extended(value).unwrap(), Some((20, 2)));
        }
        let mut both = fluid.clone();
        both.full_charges = Some(500);
        let mut bundle = several(side, 2, 10);
        bundle.offer_count = 2;
        for value in [both, bundle, several(side, 101, 1)] {
            assert!(matches!(extended(&value), Err(NpcTradeError::InvalidInput)));
        }
    }

    let paid = [entry(10, 1, coin(Coin::Gold), 20)];
    let bought = plan_buy(&buy, 20, 2, 2, &paid, Type2EventTuple::V1, false).unwrap();
    let minted: Vec<_> = bought
        .lines
        .iter()
        .filter(|line| line.kind == NpcTradeLineKind::ItemMint)
        .map(|line| (line.quantity_after, line.item_instance_id))
        .collect();
    assert_eq!(minted.len(), 2);
    assert!(minted.iter().all(|(quantity, _)| *quantity == 1));
    assert_ne!(minted[0].1, minted[1].1);
    assert_eq!(bought.burned_gold_units, 20);
    // Every item needs its own place, and the coins pay for all of them.
    assert!(matches!(
        plan_buy(&buy, 20, 2, 1, &paid, Type2EventTuple::V1, false),
        Err(NpcTradeError::DoesNotFit)
    ));
    let short = [entry(10, 1, coin(Coin::Gold), 19)];
    assert!(matches!(
        plan_buy(&buy, 20, 2, 20, &short, Type2EventTuple::V1, false),
        Err(NpcTradeError::InsufficientFunds)
    ));

    let held = [
        entry(11, 3, sword(), 1),
        entry(12, 2, sword(), 1),
        entry(13, 1, sword(), 1),
    ];
    let sold = plan_sell(&sell, 20, 2, 20, (&held, &held)).unwrap();
    assert_eq!(
        sold.lines
            .iter()
            .filter(|line| line.kind == NpcTradeLineKind::ItemBurn)
            .map(|line| (line.item_instance_id, line.quantity_after))
            .collect::<Vec<_>>(),
        [(id(11), 0), (id(12), 0)]
    );
    assert!(matches!(
        plan_sell(&sell, 20, 2, 20, (&held[..1], &held[..1])),
        Err(NpcTradeError::ItemNotFound)
    ));

    let world = WorldId::decode(&id(1)).unwrap();
    let channel = ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    };
    for (value, plan) in [(&buy, &bought), (&sell, &sold)] {
        let message = trade_message(
            &fence,
            world,
            channel,
            &id(4),
            value,
            (2, 20, false),
            (plan, None, &Default::default(), None),
        );
        let wire = encode_npc_trade_event(
            NpcTradeEventIdentity {
                event_id: value.event_id,
                transaction_id: value.transaction_id,
                occurred_at_unix_ms: value.occurred_at_unix_ms,
                server_build_id: SERVER_BUILD_ID,
            },
            message.clone(),
            Type2EventTuple::V1,
        )
        .unwrap();
        assert_eq!(decode_npc_trade_envelope(&wire).unwrap().1, message);
    }
}

fn furniture_kit(quantity: u32, unit_price: u64) -> (NpcTradeRequest, TypedDefinitionRef) {
    let item = |key: &str| TypedDefinitionRef {
        revision_ref: "definition-r1".into(),
        ..definition("Item", key)
    };
    let mut value = request(NpcTradeSide::Buy, quantity, unit_price);
    value.item = facts(
        item("oteryn:item.tibia.i23398"),
        ItemStackClass::NonStackable,
    );
    (value, item("oteryn:item.tibia.i36951"))
}

/// Crystal 201189f8 game.cpp 2761-2767: three units of furniture are three kits, and the
/// furniture is part of the request and of the audit event.
#[test]
fn furniture_of_a_shop_is_bought_as_one_kit_for_each_unit() {
    use crate::durability::npc_trade_audit::decode_npc_trade_envelope;
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    };

    let (buy, target) = furniture_kit(3, 50);
    shop_kit::validate(&buy, &target).unwrap();
    assert_eq!(validate_extended(&buy, false).unwrap(), Some((150, 3)));
    let offered = shop_kit::offered(&buy, Some(&target)).unwrap();
    assert_eq!(offered.item.definition, target);
    assert!(shop_kit::offered(&buy, None).is_none());

    let refused = |change: fn(&mut NpcTradeRequest, &mut TypedDefinitionRef)| {
        let (mut value, mut target) = furniture_kit(3, 50);
        change(&mut value, &mut target);
        assert!(matches!(
            shop_kit::validate(&value, &target),
            Err(NpcTradeError::InvalidInput)
        ));
    };
    refused(|value, _| value.cause.side = NpcTradeSide::Sell);
    refused(|value, _| value.offer_count = 2);
    refused(|value, target| value.item.definition = target.clone());
    refused(|value, target| *target = value.item.definition.clone());
    refused(|_, target| target.revision_ref = "definition-r2".into());

    // Another furniture is another request; the same one replays.
    let mut other = target.clone();
    other.production_key = "oteryn:item.tibia.i36952".into();
    let bound = |target| shop_kit::bind(vec![7; 32], target);
    assert_eq!(bound(&target), bound(&target));
    assert_ne!(bound(&target), bound(&other));
    assert_ne!(bound(&target), vec![7; 32]);

    let paid = [entry(10, 1, coin(Coin::Platinum), 2)];
    let plan = |capacity| plan_buy(&buy, 150, 3, capacity, &paid, Type2EventTuple::V1, false);
    // Room for only two of the kits refuses all three.
    assert!(matches!(plan(3), Err(NpcTradeError::DoesNotFit)));
    let plan = plan(4).unwrap();
    let world = WorldId::decode(&id(1)).unwrap();
    let channel = ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let mut message = trade_message(
        &fence,
        world,
        channel,
        &id(4),
        &buy,
        (3, 150, false),
        (&plan, None, &Default::default(), None),
    );
    message.shop_kit_target = Some(audit_definition(&target));
    let wire = encode_npc_trade_event(
        NpcTradeEventIdentity {
            event_id: buy.event_id,
            transaction_id: buy.transaction_id,
            occurred_at_unix_ms: buy.occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID,
        },
        message.clone(),
        Type2EventTuple::V1,
    )
    .unwrap();
    assert_eq!(decode_npc_trade_envelope(&wire).unwrap().1, message);

    let mut hireling = message.clone();
    hireling.cause.as_mut().unwrap().npc_key = crate::durability::house_hireling::npc_key(id(60));
    let mut bare = message.clone();
    for line in bare.lines.iter_mut().rev().take(3) {
        line.after.as_mut().unwrap().definition = Some(audit_definition(&target));
    }
    let mut empty = message.clone();
    empty.shop_kit_target = Some(audit_definition(&buy.item.definition));
    // `check_npc_trade` refuses every trade of several items, so the encoder judges these.
    for (case, forged) in [("hireling", hireling), ("bare", bare), ("empty", empty)] {
        let encoded = encode_npc_trade_event(
            NpcTradeEventIdentity {
                event_id: buy.event_id,
                transaction_id: buy.transaction_id,
                occurred_at_unix_ms: buy.occurred_at_unix_ms,
                server_build_id: SERVER_BUILD_ID,
            },
            forged,
            Type2EventTuple::V1,
        );
        assert!(encoded.is_err(), "{case}");
    }
}

/// Exercise the actual producer and codec together: quantity is purchase count, not
/// delivered stack units. These typed fence fields are audit test data, not live authority.
#[test]
fn bundled_buy_and_sell_plans_encode_purchase_quantity_and_actual_item_units() {
    use crate::durability::npc_trade_audit::{check_npc_trade, decode_npc_trade_envelope};
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    };

    let world = WorldId::decode(&id(1)).unwrap();
    let channel = ChannelId::decode(&id(2)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(world, channel),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    };
    for (quantity, count, expected_units) in [(2, 5, 10), (20, 5, 100)] {
        for side in [NpcTradeSide::Buy, NpcTradeSide::Sell] {
            let mut value = request(side, quantity, 3);
            value.offer_count = count;
            let (total, units) = priced(&value).unwrap();
            assert_eq!((total, units), (u64::from(quantity) * 3, expected_units));
            let plan = if side == NpcTradeSide::Buy {
                plan_buy(
                    &value,
                    total,
                    units,
                    20,
                    &[entry(10, 1, coin(Coin::Gold), 100)],
                    Type2EventTuple::V1,
                    false,
                )
                .unwrap()
            } else {
                let entries = [entry(10, 1, sword(), expected_units)];
                plan_sell(&value, total, units, 20, (&entries, &entries)).unwrap()
            };
            let message = trade_message(
                &fence,
                world,
                channel,
                &id(4),
                &value,
                (quantity, total, false),
                (&plan, None, &Default::default(), None),
            );
            assert_eq!(
                (
                    message.quantity,
                    message.unit_price,
                    message.total_gold_units
                ),
                (quantity, 3, total)
            );
            let moved_units = if side == NpcTradeSide::Buy {
                {
                    message
                        .lines
                        .last()
                        .unwrap()
                        .after
                        .as_ref()
                        .unwrap()
                        .quantity
                }
            } else {
                {
                    let line = message.lines.first().unwrap();
                    line.before.as_ref().unwrap().quantity - line.after.as_ref().unwrap().quantity
                }
            };
            assert_eq!(moved_units, expected_units);
            for tuple in [Type2EventTuple::V1, Type2EventTuple::V2] {
                let wire = encode_npc_trade_event(
                    NpcTradeEventIdentity {
                        event_id: value.event_id,
                        transaction_id: value.transaction_id,
                        occurred_at_unix_ms: value.occurred_at_unix_ms,
                        server_build_id: SERVER_BUILD_ID,
                    },
                    message.clone(),
                    tuple,
                )
                .unwrap();
                assert_eq!(decode_npc_trade_envelope(&wire).unwrap().1, message);
            }
            // Change only the item custody quantity, retaining valid price/conservation
            // and all other states: no integral positive offer count can explain it.
            let mut broken = message;
            if side == NpcTradeSide::Buy {
                {
                    broken
                        .lines
                        .last_mut()
                        .unwrap()
                        .after
                        .as_mut()
                        .unwrap()
                        .quantity = expected_units - 1
                }
            } else {
                {
                    broken
                        .lines
                        .first_mut()
                        .unwrap()
                        .before
                        .as_mut()
                        .unwrap()
                        .quantity = expected_units - 1
                }
            }
            assert_eq!(check_npc_trade(&broken), Err(AuditError::InvalidInput));
        }
    }
}

#[test]
fn buy_bank_fallback_burns_every_coin_and_never_changes_junior_or_v1_rules() {
    let value = request(NpcTradeSide::Buy, 1, 250);
    let entries = vec![
        entry(10, 3, coin(Coin::Gold), 10),
        entry(11, 2, coin(Coin::Platinum), 2),
    ];
    let plan = plan_buy(&value, 250, 1, 20, &entries, Type2EventTuple::V2, false)
        .expect("coins then bank");
    assert_eq!(plan.bank_debit_gold_units, 40);
    assert_eq!(plan.burned_gold_units, 210);
    assert_eq!(plan.minted_gold_units, 0);
    assert!(
        plan.lines
            .iter()
            .filter(|l| l.kind == NpcTradeLineKind::CoinBurn)
            .all(|l| l.quantity_after == 0)
    );
    for (tuple, junior) in [(Type2EventTuple::V1, false), (Type2EventTuple::V2, true)] {
        assert!(matches!(
            plan_buy(&value, 250, 1, 20, &entries, tuple, junior),
            Err(NpcTradeError::InsufficientFunds)
        ));
    }
    let bank_only = plan_buy(&value, 250, 1, 1, &[], Type2EventTuple::V2, false)
        .expect("bank only still fits bag");
    assert_eq!(bank_only.bank_debit_gold_units, 250);
    assert_eq!(bank_only.lines.len(), 1);
    assert_eq!(bank_only.burned_gold_units, 0);
    assert!(matches!(
        plan_buy(&value, 250, 1, 0, &[], Type2EventTuple::V2, false),
        Err(NpcTradeError::DoesNotFit)
    ));
}

#[test]
fn only_albinius_exact_blank_scroll_offer_activates_the_durable_gate() {
    let mut value = request(NpcTradeSide::Buy, 1, 25_000);
    value.cause.npc_key = ALBINIUS.into();
    value.item.definition.production_key = BLANK_IMBUEMENT_SCROLL.into();
    value.offer_count = 1;
    assert!(is_albinius_blank_scroll(&value));

    value.unit_price += 1;
    assert!(!is_albinius_blank_scroll(&value));
    value.unit_price -= 1;
    value.cause.npc_key = "oteryn:npc.someone_else".into();
    assert!(!is_albinius_blank_scroll(&value));
}

#[test]
fn srv9b_subtype_binding_and_native_single_item_shapes() {
    use crate::foundation::{
        ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
    };
    let world = WorldId::decode(&id(1)).unwrap();
    let fence = CurrentCharacterItemFence {
        character_id: CharacterId::from_bytes(id(3)).unwrap(),
        game_session_id: GameSessionId::decode(&id(50)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(world, ChannelId::decode(&id(2)).unwrap()),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
    };
    let mut value = request(NpcTradeSide::Buy, 1, 2);
    value.item = facts(
        definition("Item", "oteryn:item.tibia.i2880"),
        ItemStackClass::NonStackable,
    );
    let ordinary = request_binding(&fence, world, &value, false);
    value.fluid_subtype = Some(0);
    let empty = request_binding(&fence, world, &value, false);
    value.fluid_subtype = Some(3);
    let beer = request_binding(&fence, world, &value, false);
    assert_ne!(ordinary, empty);
    assert_ne!(empty, beer);
    assert!(validate(&value, false).is_ok());
    value.quantity = 2;
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    value.quantity = 1;
    value.offer_count = 3;
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    value.offer_count = 1;
    value.fluid_subtype = Some(21);
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
    value.fluid_subtype = None;
    value.item.definition = definition("Item", "oteryn:item.tibia.i50293");
    let plain_wrap = request_binding(&fence, world, &value, false);
    value.full_charges = Some(500);
    let charged = request_binding(&fence, world, &value, false);
    assert_ne!(plain_wrap, charged);
    assert_ne!(ordinary, charged);
    assert!(validate(&value, false).is_ok());
    value.full_charges = Some(0);
    assert!(matches!(
        validate(&value, false),
        Err(NpcTradeError::InvalidInput)
    ));
}

#[test]
fn worldchg_trader_selected_yasir_position_uses_committed_town_and_floor_convention() {
    use oteryn_gameplay_world_change::daily::{DailyWorldChanges, OrientalTraderTown};
    let mut day = DailyWorldChanges::roll(3, 1, 1, |_| u64::MAX);
    assert!(!selected_yasir_position(&day, (33102, 32884, 6)));
    for town in [
        OrientalTraderTown::Ankrahmun,
        OrientalTraderTown::Carlin,
        OrientalTraderTown::LibertyBay,
    ] {
        day.oriental_trader = Some(town);
        let (x, y, z) = town.yasir_position();
        assert!(selected_yasir_position(&day, (x, y, z)));
        assert!(
            !selected_yasir_position(&day, (x, y, -z)),
            "source z is positive, unlike NPC placement floor"
        );
        assert!(!selected_yasir_position(&day, (x + 1, y, z)));
        assert!(!selected_yasir_position(&day, (x, y + 1, z)));
    }
}

#[test]
fn worldchg_trader_source_binding_preserves_legacy_and_separates_selected_ships() {
    let legacy = vec![7; 32];
    assert_eq!(bind_yasir_position(legacy.clone(), None), legacy);
    let ankrahmun = bind_yasir_position(legacy.clone(), Some((33102, 32884, 6)));
    assert_eq!(
        ankrahmun,
        bind_yasir_position(legacy.clone(), Some((33102, 32884, 6)))
    );
    assert_ne!(
        ankrahmun,
        bind_yasir_position(legacy.clone(), Some((32400, 31815, 6)))
    );
    assert_ne!(
        ankrahmun,
        bind_yasir_position(legacy, Some((33102, 32884, -6)))
    );
}

#[test]
fn sinatuki_fixed_exchange_mints_five_shards() {
    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = "oteryn:npc.sinatuki".into();
    value.item.definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i7290".into(),
        revision_ref: "definition-r1".into(),
    };
    value.offer_count = 5;
    assert_eq!(priced(&value).unwrap(), (0, 5));
    let trout = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i7158".into(),
        revision_ref: "definition-r1".into(),
    };
    let perch = TypedDefinitionRef {
        production_key: "oteryn:item.tibia.i7159".into(),
        ..trout.clone()
    };
    let split_trout = [
        entry(10, 2, trout.clone(), 90),
        entry(11, 1, trout.clone(), 20),
    ];
    let (plan, input, taken) = sinatuki_exchange::plan(&value, 2, &split_trout).unwrap();
    assert_eq!((input, taken), (trout.clone(), 100));
    assert_eq!(plan.lines[0].quantity_after, 0);
    assert_eq!(plan.lines[1].quantity_after, 10);
    assert_eq!(plan.lines[2].quantity_after, 5);

    let both = [
        entry(10, 2, trout.clone(), 99),
        entry(11, 1, perch.clone(), 100),
    ];
    let (plan, input, taken) = sinatuki_exchange::plan(&value, 2, &both).unwrap();
    assert_eq!((input, taken), (trout.clone(), 99));
    assert_eq!(plan.lines[0].quantity_after, 0);
    assert_eq!(plan.lines[1].quantity_after, 5);

    let mixed = [entry(10, 2, trout, 98), entry(11, 1, perch, 2)];
    assert!(matches!(
        sinatuki_exchange::plan(&value, 2, &mixed),
        Err(NpcTradeError::ItemNotFound)
    ));

    value.offer_count = 4;
    assert!(priced(&value).is_err());
}

#[test]
fn sinatuki_fixed_exchange_skips_species_that_exceeds_burn_line_limit() {
    use sinatuki_exchange::{NPC, SHARD, plan};

    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = NPC.into();
    value.item.definition = TypedDefinitionRef {
        revision_ref: "definition-r1".into(),
        ..definition("Item", SHARD)
    };
    value.offer_count = 5;
    let trout = TypedDefinitionRef {
        production_key: "oteryn:item.tibia.i7158".into(),
        ..value.item.definition.clone()
    };
    let perch = TypedDefinitionRef {
        production_key: "oteryn:item.tibia.i7159".into(),
        ..trout.clone()
    };
    let stacks = [
        entry(10, 1, trout.clone(), 25),
        entry(11, 2, trout.clone(), 25),
        entry(12, 3, trout.clone(), 25),
        entry(13, 4, trout.clone(), 25),
        entry(14, 5, perch.clone(), 100),
    ];

    let (result, input, taken) = plan(&value, 5, &stacks).unwrap();
    assert_eq!((input, taken), (perch, 100));
    assert_eq!(result.lines.len(), 2);
    assert_eq!(result.lines[0].kind, NpcTradeLineKind::ItemBurn);
    assert_eq!(result.lines[0].item_instance_id, id(14));
    assert_eq!(result.lines[0].quantity_after, 0);
    assert_eq!(result.lines[1].kind, NpcTradeLineKind::ItemMint);
    assert_eq!(result.lines[1].quantity_after, 5);
}

#[test]
fn sinatuki_fixed_exchange_accepts_99_from_three_largest_stacks() {
    use sinatuki_exchange::{NPC, SHARD, plan};

    let mut value = request(NpcTradeSide::Exchange, 1, 0);
    value.cause.npc_key = NPC.into();
    value.item.definition = TypedDefinitionRef {
        revision_ref: "definition-r1".into(),
        ..definition("Item", SHARD)
    };
    value.offer_count = 5;
    let trout = TypedDefinitionRef {
        production_key: "oteryn:item.tibia.i7158".into(),
        ..value.item.definition.clone()
    };
    let stacks = [
        entry(10, 1, trout.clone(), 1),
        entry(11, 2, trout.clone(), 33),
        entry(12, 3, trout.clone(), 33),
        entry(13, 4, trout.clone(), 33),
    ];

    let (result, input, taken) = plan(&value, 4, &stacks).unwrap();
    assert_eq!((input, taken), (trout, 99));
    assert_eq!(result.lines.len(), 4);
    for (line, tag) in result.lines[..3].iter().zip(11..=13) {
        assert_eq!(line.kind, NpcTradeLineKind::ItemBurn);
        assert_eq!(line.item_instance_id, id(tag));
        assert_eq!((line.quantity_before, line.quantity_after), (33, 0));
    }
    assert_eq!(result.lines[3].kind, NpcTradeLineKind::ItemMint);
    assert_eq!(result.lines[3].quantity_after, 5);
}

#[test]
fn item_currency_trade_prices_both_legs_in_the_authored_definition() {
    let currency = facts(
        definition("Item", "oteryn:item.tibia.i8775"),
        ItemStackClass::Stackable {
            proven_maximum: None,
        },
    );
    let buy = request(NpcTradeSide::Buy, 2, 3);
    let carried = [
        entry(10, 3, coin(Coin::Gold), 100),
        entry(11, 2, currency.definition.clone(), 10),
    ];
    let (plan, gold, units) = item_currency::plan(
        &buy,
        &currency,
        Some(priced(&buy).unwrap()),
        20,
        (&carried, &[]),
    )
    .unwrap();
    assert_eq!((gold, units), (0, 2));
    assert_eq!(plan.lines.len(), 2);
    assert_eq!(plan.lines[0].item_instance_id, id(11));
    assert_eq!(plan.lines[0].quantity_after, 4);
    assert_eq!(
        trade_line_definition(&buy, &plan.lines[0], Some(&currency.definition)),
        &currency.definition
    );
    assert_eq!(
        trade_line_definition(&buy, &plan.lines[1], Some(&currency.definition)),
        &buy.item.definition
    );

    let sell = request(NpcTradeSide::Sell, 2, 3);
    let carried = [entry(12, 1, sell.item.definition.clone(), 2)];
    let (plan, gold, units) = item_currency::plan(
        &sell,
        &currency,
        Some(priced(&sell).unwrap()),
        20,
        (&carried, &carried),
    )
    .unwrap();
    assert_eq!((gold, units), (0, 2));
    assert_eq!(plan.lines[1].quantity_after, 6);
    assert_eq!(
        trade_line_definition(&sell, &plan.lines[1], Some(&currency.definition)),
        &currency.definition
    );
}

#[test]
fn item_currency_trade_refuses_missing_or_wrong_revision_without_a_debit_plan() {
    let currency = facts(
        definition("Item", "oteryn:item.tibia.i8775"),
        ItemStackClass::Stackable {
            proven_maximum: None,
        },
    );
    let mut wrong = currency.definition.clone();
    wrong.revision_ref = "oteryn:rev.2".into();
    let buy = request(NpcTradeSide::Buy, 1, 6);
    for inventory in [
        vec![],
        vec![entry(10, 1, wrong, 100)],
        vec![entry(11, 1, coin(Coin::Gold), 100)],
    ] {
        assert!(matches!(
            item_currency::plan(
                &buy,
                &currency,
                Some(priced(&buy).unwrap()),
                20,
                (&inventory, &[])
            ),
            Err(NpcTradeError::InsufficientFunds)
        ));
    }
}
