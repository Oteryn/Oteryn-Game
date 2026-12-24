use super::*;
use imbuement_cause::{
    IMBUEMENT_ACTION_APPLY, IMBUEMENT_ACTION_CLEAR, IMBUEMENT_FEE_INPUTS_MAX,
    IMBUEMENT_MATERIAL_LINES_MAX, IMBUEMENT_MATERIALS_MAX,
};

fn item(id: u8, key: &str, quantity: u32) -> OneItemStateV1 {
    OneItemStateV1 {
        item_instance_id: uuid(id),
        world_id: uuid(1),
        definition: Some(OneItemTypedDefinitionRevisionV1 {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "r".repeat(512),
        }),
        quantity,
        lifecycle: if quantity == 0 {
            ITEM_LIFECYCLE_RETIRED
        } else {
            ITEM_LIFECYCLE_LIVE
        },
        key_number: 0,
    }
}

fn apply() -> OneItemImbuementV1 {
    OneItemImbuementV1 {
        occurrence: uuid(70),
        action: IMBUEMENT_ACTION_APPLY,
        item: Some(item(90, "oteryn:item.tibia.i3264", 1)),
        placement_ordinal: u64::MAX,
        slot: 2,
        category: 19,
        imbuement_key: "k".repeat(512),
        imbuement_revision: "r".repeat(512),
        tier: 3,
        materials: (0..IMBUEMENT_MATERIALS_MAX as u8)
            .map(|n| OneItemImbuementMaterialV1 {
                before: Some(item(91 + n, "oteryn:item.tibia.i11444", 100)),
                after: Some(item(91 + n, "oteryn:item.tibia.i11444", u32::from(n) * 40)),
                placement_ordinal: u64::MAX - 1 - u64::from(n),
                source_parent_item_instance_id: None,
            })
            .collect(),
    }
}

/// The widest fee: every allowed coin line whole, two change mints, every revision at its
/// registered bound.
fn fee(imbuement: OneItemImbuementV1) -> OneItemFeeBurnV1 {
    let gold = imbuement.fee_gold_units().unwrap();
    fee_at_price(imbuement, gold)
}

fn fee_at_price(imbuement: OneItemImbuementV1, fee: u64) -> OneItemFeeBurnV1 {
    let wide = |state: &mut Option<OneItemStateV1>| {
        state
            .as_mut()
            .unwrap()
            .definition
            .as_mut()
            .unwrap()
            .revision_ref = "r".repeat(512);
    };
    let lines = IMBUEMENT_FEE_INPUTS_MAX as u8;
    let crystals = u32::try_from(fee.div_ceil(10_000)).unwrap();
    let mut value = burn(
        (0..lines)
            .map(|n| {
                let mut line = coin_line(
                    if n + 1 == lines {
                        Coin::Crystal
                    } else {
                        Coin::Gold
                    },
                    100 + n,
                    100 - u64::from(n),
                    if n + 1 == lines { crystals } else { 1 },
                    0,
                );
                wide(&mut line.before);
                wide(&mut line.after);
                line
            })
            .collect(),
        fee,
    );
    let burned = 10_000 * u64::from(crystals) + u64::from(lines) - 1;
    let change = burned - fee;
    value.burned_gold_units = burned;
    value.change_gold_units = change;
    value.change = [(Coin::Platinum, change / 100), (Coin::Gold, change % 100)]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .enumerate()
        .map(|(n, (coin, count))| {
            let mut mint = minted(coin, 120 + n as u8, count as u32, 200 + n as u64);
            wide(&mut mint.after);
            mint
        })
        .collect();
    value.cause = Some(OneItemFeeBurnCauseV1 {
        cause: Some(FeeBurnCauseV1::Imbuement(Box::new(imbuement))),
    });
    value.committed_character_revision = 1;
    value
}

fn clear() -> OneItemImbuementV1 {
    OneItemImbuementV1 {
        action: IMBUEMENT_ACTION_CLEAR,
        tier: 1,
        materials: Vec::new(),
        ..apply()
    }
}

#[test]
fn imbuement_audit_maximum_coin_inputs_materials_and_change_fit() {
    for cause in [OneItemImbuementV1 { tier: 1, ..apply() }, clear()] {
        let value = fee(cause);
        assert_eq!(value.change.len(), 2);
        assert_eq!(check_fee_burn(&value), Ok(()));
        let envelope =
            encode_fee_burn_event_with(identity(), value.clone(), Type2EventTuple::V1).unwrap();
        assert!(envelope.len() <= FEE_RL07_ENVELOPE_BYTES_MAX);
        assert_eq!(decode_fee_burn_envelope(&envelope).unwrap().1, value);
        let usage = fee_burn_usage(&value);
        assert!(usage.touched_item_instances <= FEE_RL01_TOUCHED_ITEM_INSTANCES_MAX);
        assert!(usage.participants <= FEE_RL06_PARTICIPANTS_MAX);
        assert!(usage.effect_work_units <= FEE_RL06_EFFECT_WORK_UNITS_MAX);
        let mut too_many = value;
        too_many
            .lines
            .insert(0, coin_line(Coin::Gold, 125, 120, 1, 0));
        too_many.burned_gold_units += 1;
        too_many.change_gold_units += 1;
        too_many.change[1].after.as_mut().unwrap().quantity += 1;
        assert!(check_fee_burn(&too_many).is_err());
    }
}

#[test]
fn imbuement_audit_counts_the_item_and_each_material() {
    let usage = imbuement_cause::usage(&apply());
    // Item plus three materials, the first burned whole.
    assert_eq!(usage.touched_item_instances, 4);
    assert_eq!(usage.participants, 4);
    assert_eq!(usage.location_custody_lines, 1);
    assert_eq!(usage.effect_work_units, 2 + 3 + 2 * 2);
    let usage = imbuement_cause::usage(&clear());
    assert_eq!(usage.touched_item_instances, 1);
    assert_eq!(usage.effect_work_units, 2);
}

#[test]
fn imbuement_audit_prices_by_action_and_tier() {
    for (tier, gold) in [(1, 7_500), (2, 60_000), (3, 250_000)] {
        assert_eq!(
            OneItemImbuementV1 { tier, ..apply() }.fee_gold_units(),
            Some(gold)
        );
    }
    assert_eq!(clear().fee_gold_units(), Some(15_000));
    assert_eq!(
        OneItemImbuementV1 { tier: 4, ..apply() }.fee_gold_units(),
        None
    );
    assert_eq!(
        OneItemImbuementV1 {
            action: 3,
            ..apply()
        }
        .fee_gold_units(),
        None
    );
    // A fee that differs from the cause's price is refused.
    let mut value = fee(clear());
    value.fee_gold_units = 5_000;
    value.change_gold_units = value.burned_gold_units - 5_000;
    assert!(check_fee_burn(&value).is_err());
}

#[test]
fn imbuement_audit_decodes_historical_application_fees() {
    for (tier, gold) in [(1, 5_000), (2, 30_000), (3, 200_000)] {
        let cause = OneItemImbuementV1 { tier, ..apply() };
        // New commands still resolve the current price in item_imbuement's writer.
        assert_ne!(cause.fee_gold_units(), Some(gold));
        let value = fee_at_price(cause, gold);
        let envelope =
            encode_fee_burn_event_with(identity(), value.clone(), Type2EventTuple::V1).unwrap();
        assert_eq!(decode_fee_burn_envelope(&envelope).unwrap().1, value);
    }
}

#[test]
fn imbuement_audit_refuses_each_malformed_cause() {
    assert_eq!(imbuement_cause::check(&apply()), Ok(()));
    assert_eq!(imbuement_cause::check(&clear()), Ok(()));
    let broken: [fn(&mut OneItemImbuementV1); 14] = [
        |v| v.occurrence = vec![0; 16],
        |v| v.action = 0,
        |v| v.item = None,
        |v| v.item.as_mut().unwrap().quantity = 2,
        |v| v.placement_ordinal = 0,
        |v| v.slot = 3,
        |v| v.category = 26,
        |v| v.tier = 0,
        |v| v.imbuement_key = String::new(),
        |v| v.materials.clear(),
        |v| {
            let extra = v.materials[0].clone();
            v.materials.push(extra);
        },
        // A material that is the imbued item itself.
        |v| {
            let item = v.item.clone();
            v.materials[0].before = item.clone();
            v.materials[0].after = item.map(|mut state| {
                state.quantity = 0;
                state.lifecycle = ITEM_LIFECYCLE_RETIRED;
                state
            });
        },
        // A material whose count does not fall.
        |v| v.materials[1].after = v.materials[1].before.clone(),
        |v| v.materials[2].placement_ordinal = v.placement_ordinal,
    ];
    for (index, breaks) in broken.iter().enumerate() {
        let mut value = apply();
        breaks(&mut value);
        assert_eq!(
            imbuement_cause::check(&value),
            Err(AuditError::InvalidInput),
            "case {index}"
        );
    }
    let mut value = clear();
    value.materials = apply().materials;
    assert_eq!(
        imbuement_cause::check(&value),
        Err(AuditError::InvalidInput)
    );
}

#[test]
fn t174_imbuement_audit_accepts_each_explicit_scroll_category() {
    for category in 20..=25 {
        assert_eq!(
            imbuement_cause::check(&OneItemImbuementV1 {
                category,
                ..apply()
            }),
            Ok(())
        );
    }
}

/// `lines` whole stacks of one bag.
fn from_a_bag(lines: u8) -> OneItemImbuementV1 {
    let material = |n: u8, quantity: u32| {
        let mut state = item(150 + n, "oteryn:item.tibia.i11444", quantity);
        state.definition.as_mut().unwrap().revision_ref = "definition-r1".into();
        state
    };
    OneItemImbuementV1 {
        tier: 1,
        materials: (0..lines)
            .map(|n| OneItemImbuementMaterialV1 {
                before: Some(material(n, 1)),
                after: Some(material(n, 0)),
                placement_ordinal: u64::from(n) + 1,
                source_parent_item_instance_id: Some(uuid(140)),
            })
            .collect(),
        ..apply()
    }
}

#[test]
fn imbuement_audit_takes_eighteen_stacks_and_three_coin_lines() {
    let lines = u8::try_from(IMBUEMENT_MATERIAL_LINES_MAX).unwrap();
    let mut value = burn(
        vec![
            coin_line(Coin::Platinum, 100, 100, 50, 0),
            coin_line(Coin::Crystal, 101, 99, 1, 0),
        ],
        7_500,
    );
    value.burned_gold_units = 15_000;
    value.change_gold_units = 7_500;
    value.change = vec![minted(Coin::Platinum, 120, 75, 200)];
    value.cause = Some(OneItemFeeBurnCauseV1 {
        cause: Some(FeeBurnCauseV1::Imbuement(Box::new(from_a_bag(lines)))),
    });
    assert_eq!(check_fee_burn(&value), Ok(()));
    assert_eq!(
        fee_burn_usage(&value).touched_item_instances,
        FEE_RL01_TOUCHED_ITEM_INSTANCES_MAX
    );
    let envelope =
        encode_fee_burn_event_with(identity(), value.clone(), Type2EventTuple::V1).unwrap();
    assert_eq!(decode_fee_burn_envelope(&envelope).unwrap().1, value);
    assert_eq!(
        imbuement_cause::check(&from_a_bag(lines + 1)),
        Err(AuditError::InvalidInput)
    );
    // A fourth coin line has no room beside eighteen stacks.
    value
        .lines
        .insert(0, coin_line(Coin::Gold, 102, 98, 100, 0));
    value.burned_gold_units += 100;
    value.change_gold_units += 100;
    value.change[0] = minted(Coin::Platinum, 120, 76, 200);
    assert_eq!(check_fee_burn(&value), Err(AuditError::CapacityExceeded));
}

#[test]
fn imbuement_audit_names_the_bag_of_a_material_and_keeps_direct_bytes() {
    // Ordinals belong to one container: a bag may repeat one of the backpack or of another bag.
    let mut value = apply();
    value.materials[1].source_parent_item_instance_id = Some(uuid(140));
    value.materials[1].placement_ordinal = value.placement_ordinal;
    value.materials[2].source_parent_item_instance_id = Some(uuid(141));
    value.materials[2].placement_ordinal = value.placement_ordinal;
    assert_eq!(imbuement_cause::check(&value), Ok(()));
    let broken: [fn(&mut OneItemImbuementV1); 5] = [
        // Two stacks of one bag at one ordinal.
        |v| v.materials[2].source_parent_item_instance_id = Some(uuid(140)),
        // The bag is the imbued item, or a consumed stack.
        |v| v.materials[1].source_parent_item_instance_id = Some(uuid(90)),
        |v| v.materials[1].source_parent_item_instance_id = Some(uuid(91)),
        |v| v.materials[1].source_parent_item_instance_id = Some(vec![0; 16]),
        |v| v.materials[1].placement_ordinal = 0,
    ];
    for (index, breaks) in broken.iter().enumerate() {
        let mut broken = value.clone();
        breaks(&mut broken);
        assert_eq!(
            imbuement_cause::check(&broken),
            Err(AuditError::InvalidInput),
            "case {index}"
        );
    }

    let kinds = |count: u8| {
        let mut value = from_a_bag(4);
        for (n, material) in (0_u8..).zip(&mut value.materials) {
            for state in [&mut material.before, &mut material.after] {
                state
                    .as_mut()
                    .unwrap()
                    .definition
                    .as_mut()
                    .unwrap()
                    .production_key = format!("oteryn:item.tibia.i{}", n.min(count - 1));
            }
        }
        value
    };
    assert_eq!(imbuement_cause::check(&kinds(3)), Ok(()));
    assert_eq!(
        imbuement_cause::check(&kinds(4)),
        Err(AuditError::InvalidInput)
    );

    /// The material as it was before migration 5227.
    #[derive(Clone, PartialEq, Eq, Message)]
    struct MaterialWithoutBag {
        #[prost(message, optional, tag = "1")]
        before: Option<OneItemStateV1>,
        #[prost(message, optional, tag = "2")]
        after: Option<OneItemStateV1>,
        #[prost(uint64, tag = "3")]
        placement_ordinal: u64,
    }
    let direct = apply().materials.remove(0);
    assert_eq!(
        direct.encode_to_vec(),
        MaterialWithoutBag {
            before: direct.before.clone(),
            after: direct.after.clone(),
            placement_ordinal: direct.placement_ordinal,
        }
        .encode_to_vec()
    );
}
