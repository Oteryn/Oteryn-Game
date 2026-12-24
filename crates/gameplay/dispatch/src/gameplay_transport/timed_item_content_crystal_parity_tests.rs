//! I05 parity: timed equipment budgets and paired forms the timed-item path reads, against
//! Crystal `201189f8` `data/items/items.xml` (`duration` seconds, `charges`, `transformEquipTo`,
//! `transformDeEquipTo`, `decayTo`). Crystal also supplies the corrected Ethereal Ring decay target.
#![allow(clippy::expect_used, clippy::panic)]

use super::*;
use crate::content::native_gameplay::test_support::activated_with_loot_tables;

fn native() -> crate::content::ContentActivationController {
    let world =
        crate::foundation::WorldId::decode(&[1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1])
            .expect("world");
    activated_with_loot_tables(world, None).0
}

fn typed_of(native: &NativeGameplayState, id: u32) -> Option<TypedDefinitionRef> {
    let key = format!("oteryn:item.tibia.i{id}");
    let revision = native.item_index()?.revision(&key)?;
    Some(TypedDefinitionRef {
        family: "Item".into(),
        production_key: key,
        revision_ref: revision.into(),
    })
}

fn key(id: u32) -> String {
    format!("oteryn:item.tibia.i{id}")
}

fn native_state(controller: &crate::content::ContentActivationController) -> &NativeGameplayState {
    controller
        .active()
        .and_then(|active| active.native_gameplay())
        .expect("native gameplay")
}

/// Energy ring 3051 -> 3088 (600 s, no decay item) and soft boots 6529 -> 3549 (14,400 s, decays
/// to worn soft boots 6530) are admitted with Crystal's paired form, budget and decay target.
#[test]
fn i05_crystal_timed_equipment_budgets_match() {
    let controller = native();
    let native = native_state(&controller);
    for (base, active, seconds, decay) in
        [(3051, 3088, 600, None), (6529, 3549, 14_400, Some(6530))]
    {
        let definition = typed_of(native, base).expect("admitted");
        let equipped = equipped_definition(native, &definition).expect("equipped form");
        assert_eq!(equipped.production_key, key(active), "{base}");
        let (facts, target) = facts(native, &definition).expect("timed facts");
        assert_eq!(facts.full.charges(), None, "{base}");
        assert_eq!(facts.full.remaining_ms(), Some(seconds * 1_000), "{base}");
        assert_eq!(
            target.map(|target| target.definition.production_key),
            decay.map(key),
            "{base}"
        );
    }
}

#[test]
fn cledwyn_exchange_rewards_equip_and_expire_to_the_discharged_item() {
    use crate::domain::timed_item::{ExpireReason, LaneWriteKind};
    use crate::domain::timed_item_host::{HostedItem, TimedItemDefinition, TimedItemHost};

    let controller = native();
    let native = native_state(&controller);
    let callbacks =
        oteryn_gameplay_quests::quest::reward_callbacks::load().expect("exchange recipes");
    for (dormant, worn, seconds, discharged) in [
        (30344, 30345, 7200, 29429),
        (30342, 30343, 3600, 29428),
        (31557, 31616, 3600, 31621),
        (30403, 30402, 7200, 30401),
        (32621, 32635, 7200, 32636),
        (39177, 39178, 10800, 39179),
        (39180, 39181, 10800, 39182),
        (39183, 39184, 10800, 39185),
        (39233, 39234, 7200, 39235),
        (50147, 50148, 10800, 50149),
        (50154, 50155, 7200, 50156),
    ] {
        let recipe = callbacks
            .iter()
            .find(|r| r.key == format!("oteryn:quest-reward/cledwyn-exchange-{dormant}"))
            .expect("paid recipe");
        assert!(recipe.take.iter().any(|r| r.item == key(discharged)));
        assert_eq!(
            recipe.give.as_ref().expect("enchanted reward").item,
            key(dormant)
        );
        let definition = typed_of(native, dormant).expect("carried definition");
        let equipped = equipped_definition(native, &definition).expect("worn definition");
        assert_eq!(equipped.production_key, key(worn));
        let (budget, target) = facts(native, &definition).expect("worn item clock");
        assert_eq!(budget.full.remaining_ms(), Some(seconds * 1000));
        let mut host = TimedItemHost::new(1000).expect("equipment clock");
        host.host_live(
            vec![HostedItem {
                item_instance_id: [7; 16],
                definition: TimedItemDefinition {
                    definition: equipped.clone(),
                    full: budget.full,
                    decay_target: target.map(|t| t.definition),
                },
                row: None,
            }],
            0,
        )
        .expect("first wear after exchange");
        host.advance(seconds * 1000);
        let writes = host.due_writes(seconds * 1000, || [8; 16], |_| None);
        let [expiry] = writes.as_slice() else {
            panic!("expected one expiry for {worn}");
        };
        assert_eq!(
            expiry.write.kind,
            LaneWriteKind::Expire {
                reason: ExpireReason::TimeExhausted
            }
        );
        assert_eq!(
            expiry
                .definition
                .decay_target
                .as_ref()
                .expect("expiry target")
                .production_key,
            key(discharged)
        );
        assert_eq!(
            transform(native, &equipped, ReferenceTransformKind::Deequip)
                .expect("unequip")
                .production_key,
            definition.production_key
        );
    }
}

/// Stone skin amulet 3081: Crystal `charges` 5, no duration, removed when spent.
#[test]
fn i05_crystal_charged_amulet_matches() {
    let controller = native();
    let native = native_state(&controller);
    let definition = typed_of(native, 3081).expect("admitted");
    let (facts, target) = facts(native, &definition).expect("timed facts");
    assert_eq!(facts.full.charges(), Some(5));
    assert_eq!(facts.full.remaining_ms(), None);
    assert!(target.is_none());
}

#[test]
fn death_ring_uses_client_active_time_budget() {
    let controller = native();
    let native = native_state(&controller);
    let definition = typed_of(native, 6299).expect("death ring");
    let equipped = equipped_definition(native, &definition).expect("active death ring");
    assert_eq!(equipped.production_key, key(6300));
    let (budget, target) = facts(native, &definition).expect("active death ring budget");
    // Client Cyclopedia capture "Total Expire Time": 7 minutes, 30 seconds.
    assert_eq!(budget.full.remaining_ms(), Some(450_000));
    assert!(target.is_none());
}

/// Time ring 3053 -> 3090 (600 s) and dwarven ring 3097 -> 3099 (3,600 s, Crystal
/// `items.xml:7458-7489`, decayTo 0) are admitted with their active-time budgets and no decay
/// item. The power, sword, axe and club rings 3050/3091/3092/3093 -> 3087/3094/3095/3096
/// (1,800 s, Crystal `items.xml:6927-6936`, `:7339-7350`, `:7392-7457`) are admitted too.
#[test]
fn i05_time_and_skill_rings_keep_their_worn_budgets() {
    let controller = native();
    let native = native_state(&controller);
    for (base, active, seconds) in [
        (3053, 3090, 600),
        (3097, 3099, 3_600),
        (3050, 3087, 1_800),
        (3091, 3094, 1_800),
        (3092, 3095, 1_800),
        (3093, 3096, 1_800),
    ] {
        let definition = typed_of(native, base).expect("ring admitted");
        assert_eq!(
            equipped_definition(native, &definition)
                .expect("active form")
                .production_key,
            key(active),
            "{base}"
        );
        let (ring_facts, target) = facts(native, &definition).expect("timed facts");
        assert_eq!(
            ring_facts.full.remaining_ms(),
            Some(seconds * 1_000),
            "{base}"
        );
        assert_eq!(ring_facts.full.charges(), None, "{base}");
        assert!(target.is_none(), "{base}");
    }
}

#[test]
fn condition_ring_equipment_preserves_physical_custody_facts() {
    use crate::durability::character_equipment::EquipmentMoveContent as _;
    use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup as _;
    let controller = native();
    let native = native_state(&controller);
    let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
    for item in [3049, 3052, 3053, 3086, 3089, 3097, 3098, 3100] {
        let definition = typed_of(native, item).expect("source ring identity");
        let physical = crate::gameplay_transport::item_ref_admission::generation_item_facts(
            native,
            &definition,
        )
        .expect("source physical facts");
        assert_eq!(
            physical.stack,
            crate::durability::item_transfer::ItemStackClass::NonStackable
        );
        assert!(physical.weight.is_some(), "{item}");
        assert!(
            weights
                .equipment_policy(&definition.production_key, &definition.revision_ref)
                .is_some()
        );
        assert!(!weights.is_timed_item(&definition.production_key, &definition.revision_ref));
        assert!(weights.full_timed_values(&definition).is_some());
    }
}

mod t3_rings {
    use super::*;
    use crate::durability::character_equipment::{
        EquipmentMoveContent, EquipmentSnapshot, EquippedItem,
    };
    use crate::gameplay_transport::equipment_move::{durable_move, equipment_effects_owner};
    use crate::gameplay_transport::item_move::EquipmentMove;
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use crate::gameplay_transport::item_view::ItemKey;
    use crate::spell::Vocation;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
    use oteryn_gameplay_domain::domain::timed_item::{
        ExpireReason, LaneStep, LaneWriteKind, TimedItemLane,
    };
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    fn equip_ring(
        native: &NativeGameplayState,
        base: u32,
        worn: u32,
        duration_ms: u64,
    ) -> (EquipmentSnapshot, PlayerSpellState) {
        let definition = typed_of(native, base).expect("carried ring definition");
        let movement = durable_move(EquipmentMove::Equip {
            item: ItemKey::Instance([2; 16]),
            to: EquipmentSlot::Ring,
        })
        .expect("valid equip command");
        let slot = movement.to_slot.expect("destination ring slot");
        let content = NativeItemWeights(native);
        let policy = content
            .equipment_policy(&definition.production_key, &definition.revision_ref)
            .expect("ring equipment policy");
        assert!(
            policy
                .claims()
                .iter()
                .any(|(code, claims)| *code == slot && claims.is_ok())
        );
        assert!(!content.is_timed_item(&definition.production_key, &definition.revision_ref));
        assert!(content.is_plain_item(&definition.production_key, &definition.revision_ref));

        let active = equipped_definition(native, &definition).expect("worn ring definition");
        assert_eq!(active.production_key, key(worn));
        assert_eq!(
            transform(native, &active, ReferenceTransformKind::Deequip),
            Some(definition.clone())
        );
        let (budget, expiry_target) = facts(native, &definition).expect("ring decay facts");
        assert_eq!(content.full_timed_values(&definition), Some(budget.full));
        assert_eq!(budget.full.remaining_ms(), Some(duration_ms));
        assert!(
            expiry_target.is_none(),
            "Crystal decayTo=0 consumes the worn ring"
        );
        let mut clock = TimedItemLane::live_from_row(1, budget.full, 0);
        clock.advance(duration_ms - 1);
        assert_eq!(clock.live_values().remaining_ms(), Some(1));
        clock.advance(1);
        let LaneStep::Write(expiry) = clock.next_step(duration_ms, [3; 16]) else {
            panic!("expected worn ring expiry");
        };
        assert_eq!(
            expiry.kind,
            LaneWriteKind::Expire {
                reason: ExpireReason::TimeExhausted
            }
        );

        // The committed equipment snapshot retains the carried definition and instance.
        let equipment = EquipmentSnapshot {
            character: [1; 16],
            content_digest: native.source_digest(),
            character_revision: 1,
            revision: 1,
            combat_mode: None,
            items: vec![EquippedItem {
                wear: None,
                slot,
                tier: 0,
                quantity: 1,
                state_revision: 1,
                item_instance_id: movement.item,
                definition,
            }],
        };
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 8,
                magic_level: 0,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            0,
            0,
        )
        .expect("player spell state");
        install_conditions(&mut state, &equipment, native);
        state.install_equipped_wear(vec![crate::spell::cast::EquippedWear::new(
            movement.item,
            0,
            duration_ms,
            Default::default(),
        )]);
        (equipment, state)
    }

    fn install_conditions(
        state: &mut PlayerSpellState,
        equipment: &EquipmentSnapshot,
        native: &NativeGameplayState,
    ) {
        equipment_effects_owner::install_worn_conditions(state, equipment, native)
            .expect("publish worn conditions");
    }

    #[test]
    fn stealth_ring_grants_invisibility() {
        let controller = native();
        let native = native_state(&controller);
        let (mut equipment, mut state) = equip_ring(native, 3049, 3086, 600_000);
        assert_eq!(state.owned_invisible_at(0), Ok(true));
        equipment.items.clear();
        install_conditions(&mut state, &equipment, native);
        assert_eq!(state.owned_invisible_at(0), Ok(false));
    }

    fn assert_regeneration(base: u32, worn: u32, duration_ms: u64, health: u32, mana: u32) {
        let controller = native();
        let native = native_state(&controller);
        let (mut equipment, mut state) = equip_ring(native, base, worn, duration_ms);
        let mut control = state.clone();
        equipment.items.clear();
        install_conditions(&mut control, &equipment, native);
        state.restore_saved_vitals(50, 20);
        control.restore_saved_vitals(50, 20);
        for second in 1..=12 {
            if second == 7 {
                install_conditions(&mut state, &equipment, native);
            }
            let now = second * 1_000_000;
            state.settle_equipped_wear(now / 1000, false);
            assert!(
                state
                    .source_take_next_due(now, Default::default())
                    .is_none()
            );
            assert!(
                control
                    .source_take_next_due(now, Default::default())
                    .is_none()
            );
            let expected = if second < 6 { (0, 0) } else { (health, mana) };
            assert_eq!(
                (
                    state.vitals().health - control.vitals().health,
                    state.vitals().mana - control.vitals().mana
                ),
                expected,
                "second {second}"
            );
        }
    }

    #[test]
    fn life_ring_regenerates() {
        assert_regeneration(3052, 3089, 1_200_000, 2, 8);
    }

    #[test]
    fn healing_ring_regenerates() {
        assert_regeneration(3098, 3100, 450_000, 6, 24);
    }
}

#[test]
fn xdecay_worn_crystal_rows_resolve_through_the_equipment_owner()
-> Result<(), Box<dyn std::error::Error>> {
    let controller = native();
    let native = native_state(&controller);
    let capture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/content-migration/samples/crystal-item-decay-source.json"
    ))?;
    let report: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/content-migration/samples/crystal-item-decay-inventory.json"
    ))?;
    let rows = capture["records"]
        .as_array()
        .ok_or("Crystal decay capture")?;
    for row in report["records"]
        .as_array()
        .ok_or("Crystal decay inventory")?
    {
        if row["after"] != "qualified and runnable" || row["projected"] != true {
            continue;
        }
        let active = row["id"].as_u64().ok_or("active id")?;
        let source = rows
            .iter()
            .find(|source| source["id"] == active)
            .ok_or("source row")?;
        let Some(base) = source["equip_base"].as_u64() else {
            continue;
        };
        let definition = typed_of(native, u32::try_from(base)?).ok_or("inactive definition")?;
        let equipped = equipped_definition(native, &definition).ok_or("equipped form")?;
        assert_eq!(equipped.production_key, key(u32::try_from(active)?));
        let (budget, target) = facts(native, &definition).ok_or("worn budget")?;
        let seconds: u64 = match active {
            // The client Cyclopedia "Total Expire Time" supersedes Crystal.
            6300 => 450,
            22766 => 43_200,
            _ => source["duration"].as_str().ok_or("duration")?.parse()?,
        };
        assert_eq!(budget.full.remaining_ms(), Some(seconds * 1_000), "{base}");
        let target_id: u32 = source["decayTo"].as_str().ok_or("target")?.parse()?;
        assert_eq!(
            target.map(|target| target.definition.production_key),
            (target_id != 0).then(|| key(target_id)),
            "{base}"
        );
    }
    Ok(())
}
