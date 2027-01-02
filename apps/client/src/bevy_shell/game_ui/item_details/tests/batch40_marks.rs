//! An inspected player: silhouettes in the empty slots, names, tier and imbuements of the worn.
use super::*;
use crate::bevy_shell::game_ui::{art::ArtSlot, parts::HoverText};

#[test]
fn empty_slots_have_silhouettes_and_a_worn_item_its_name_tier_and_imbuements() -> TestResult {
    let (mut app, link, mut commands, _outbox) = app(true)?;
    inspect(
        &link,
        &mut commands,
        Request::Player(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: [7; 16],
            generation: 1,
        }),
    )?;
    let mut equipment = reply("Spike Sword");
    let sword = equipment.items.first_mut().ok_or("sword")?;
    (sword.slot, sword.tier) = (4, 3);
    let effect = "Powerful Void (mana leech), lasts 19:30h while fighting.";
    for (slot, value) in [(1, effect), (2, "empty")] {
        sword
            .attributes
            .push((format!("Imbuement Slot {slot}"), value.into()));
    }
    response(&link, &equipment)?;
    app.update();

    let world = app.world_mut();
    let mut drawn: Vec<_> = world
        .query::<&ArtSlot>()
        .iter(world)
        .filter(|art| art.key.starts_with("slot-"))
        .map(|art| art.key.clone())
        .collect();
    drawn.sort_unstable();
    assert_eq!(
        drawn,
        [
            "slot-ammo",
            "slot-armor",
            "slot-backpack",
            "slot-feet",
            "slot-head",
            "slot-legs",
            "slot-necklace",
            "slot-right-hand",
            "slot-ring"
        ],
        "every slot but the one with the sword"
    );
    let hints: Vec<_> = world
        .query::<&HoverText>()
        .iter(world)
        .map(|hover| hover.0.clone())
        .collect();
    for hint in ["Spike Sword", effect, "Empty Slot"] {
        assert!(hints.iter().any(|shown| shown == hint), "{hint}: {hints:?}");
    }
    let texts: Vec<_> = world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect();
    for text in ["T3", "PV", "—"] {
        assert!(texts.iter().any(|shown| shown == text), "{text}: {texts:?}");
    }
    Ok(())
}
