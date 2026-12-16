use super::*;
use crate::content::native_gameplay::{compile_native_gameplay, decode};
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::gameplay_transport::actor_spell::tests::FACTS;
use crate::spell::Vocation;
use crate::spell::cast::{CharacterCastFacts, SwingSkills};
use oteryn_gameplay_combat_rules::attack::{ranged::shot_hit_chance, target::Swing};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;

#[test]
fn distance_accuracy_adds_fifty_only_below_level_twenty() {
    let mut owner = owner();
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let mut input = NativeGameplayInput::from_manifest(&manifest).expect("spell manifest");
    input.source_world = None;
    let entry_room = crate::content::qualify_native_entry_room(
        crate::content::native_gameplay_test_world_id().expect("test world id"),
    )
    .expect("entry room for gameplay compilation");
    let native = decode(
        &compile_native_gameplay(entry_room.compiled(), &input)
            .expect("compile gameplay")
            .server_artifact,
    )
    .expect("decode gameplay")
    .state;
    let equipment = EquipmentSnapshot {
        character: uuid(5),
        content_digest: native.source_digest(),
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: [
            (5, "oteryn:item.tibia.i3350"),
            (10, "oteryn:item.tibia.i22043"),
        ]
        .into_iter()
        .map(|(slot, production_key)| EquippedItem {
            wear: None,
            tier: 0,
            slot,
            item_instance_id: uuid(slot),
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: production_key.into(),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            state_revision: 1,
        })
        .collect(),
    };
    let loadout = ranged::loadout(&native, &equipment, &[], FACTS.level)
        .flatten()
        .expect("bow and simple arrow loadout");
    let ranged::RangedDamage::Distance {
        cap,
        chance,
        launcher_bonus,
        ..
    } = loadout.damage
    else {
        unreachable!("bow uses distance damage");
    };
    let constants = AttackConstants::checked_in().expect("attack rules");
    let skill = constants.starting_skill;
    let base = shot_hit_chance(
        cap.into(),
        u32::try_from(chance).ok(),
        Some(launcher_bonus.into()),
        1,
        skill,
    )
    .expect("adjacent shot chance");
    let target = owner.runtime.visible_entities().creatures[0].actor;
    let lineage = CommandRef::new(owner.session, CommandId::new(1).expect("command id"));
    let root = GameplayDecisionRoot::from_bytes(native.source_digest());
    let entry = owner
        .attack
        .entry(&owner.runtime, owner.player, owner.session)
        .expect("live attack entry");
    for (level, roll, hit) in [
        (20, base - 1, true),
        (20, base, false),
        (19, base + 49, true),
        (19, base + 50, false),
    ] {
        let ordinal = (0..=u16::MAX)
            .find(|&ordinal| {
                swing_draw(
                    &root,
                    owner.player,
                    lineage,
                    ordinal,
                    b"hit-chance",
                    "attack.hit-chance",
                    0,
                    99,
                ) == Some(i64::from(roll))
            })
            .expect("matching deterministic roll");
        let selected = drain::SelectedSwing {
            target,
            character_facts: CharacterCastFacts {
                vocation: Vocation::Paladin,
                level,
                ..FACTS
            },
            skills: SwingSkills {
                attack: skill,
                shielding: 0,
            },
            weapon: WeaponFacts {
                weapon: SwingWeapon::Fists,
                item_key: Some(equipment.items[0].definition.production_key.clone()),
                ranged: Some(loadout.clone()),
                content_digest: native.source_digest(),
                read_at: at(T0),
            },
            swing: Swing {
                target,
                lineage,
                sequence: 0,
                at: at(T0),
            },
            ordinal,
        };
        let (damage, _) = drain::draw_swing_damage(
            entry,
            &owner.runtime,
            &selected,
            constants,
            drain::SwingDamageContext {
                root: &root,
                offence: &EquippedOffence::default(),
                pure_elemental_with_attack_points: false,
                area: false,
            },
        )
        .expect("resolved shot");
        assert_eq!(damage >= 0, hit, "level {level}, draw {roll}");
    }
}
