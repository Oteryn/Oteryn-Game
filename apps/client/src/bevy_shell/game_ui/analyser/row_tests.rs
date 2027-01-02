//! The rows of the Input Analyser and of the Drop Tracker.
use super::*;
use crate::{bevy_shell::game_ui::item_facts::pictures_in, play::PlayLink};
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_session::analyser_transport::{AnalyserDamageSource, AnalyserItemCount};
use std::num::{NonZeroU16, NonZeroU32};

fn push(outbox: &crate::play::Outbox, sequence: u64, value: Vec<AnalyserFact>) {
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence,
        new_revision: sequence + 1,
        value,
    })]);
}

/// The texts below an entity, from top to bottom.
fn texts_in(app: &App, root: Entity) -> Vec<String> {
    let world = app.world();
    let mut found = Vec::new();
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            found.push(text.0.clone());
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter().rev());
        }
    }
    found
}

#[test]
fn a_click_on_a_damage_source_lists_its_kinds_of_damage() -> TestResult {
    let (mut app, outbox) = app()?;
    select(&mut app, Tool::Input)?;
    let hit = |value, element, race| -> Result<AnalyserFact, Box<dyn std::error::Error>> {
        Ok(AnalyserFact::DamageInput {
            value: NonZeroU32::new(value).ok_or("value")?,
            element,
            source: AnalyserDamageSource::Creature(NonZeroU32::new(race)),
        })
    };
    push(
        &outbox,
        2,
        vec![
            hit(90, DamageElement::Fire, 42)?,
            hit(30, DamageElement::Ice, 42)?,
            hit(80, DamageElement::Fire, 7)?,
        ],
    );
    app.update();
    app.update();
    let row = |app: &mut App, race: u32| {
        let world = app.world_mut();
        world
            .query::<(Entity, &source_rows::Row)>()
            .iter(world)
            .find_map(|(entity, row)| (row.0 == (1, race)).then_some(entity))
    };
    let kinds = |app: &mut App, race: u32| {
        let world = app.world_mut();
        world
            .query::<(&source_rows::Types, &Text, &Node)>()
            .iter(world)
            .find(|(types, ..)| types.0 == (1, race))
            .filter(|(.., node)| node.display != Display::None)
            .map(|(_, text, _)| text.0.clone())
    };
    let first = row(&mut app, 42).ok_or("the first source")?;
    assert_eq!(texts_in(&app, first), ["Creature race #42", "60.0%"]);
    assert_eq!(kinds(&mut app, 42), None);

    app.world_mut().trigger(Activate { entity: first });
    app.update();
    assert_eq!(
        kinds(&mut app, 42).as_deref(),
        Some("Damage: 120\nFire: 90 (75.0%)\nIce: 30 (25.0%)")
    );
    assert_eq!(kinds(&mut app, 7), None);

    // More damage changes the numbers below the pointer, not the row.
    push(&outbox, 3, vec![hit(200, DamageElement::Fire, 7)?]);
    app.update();
    app.update();
    assert_eq!(row(&mut app, 42), Some(first));
    assert_eq!(texts_in(&app, first), ["Creature race #42", "30.0%"]);
    assert!(kinds(&mut app, 42).is_some());
    app.world_mut().trigger(Activate { entity: first });
    app.update();
    assert_eq!(kinds(&mut app, 42), None);
    Ok(())
}

#[test]
fn a_tracked_item_shows_its_picture_its_drops_and_the_creatures() -> TestResult {
    let coin = PlayLink::key_definition("oteryn:item.tibia.i3031").ok_or("coin")?;
    let (mut app, outbox) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .analyser_restore_settings(serde_json::json!({"tracked": [coin]}));
    push(
        &outbox,
        2,
        vec![AnalyserFact::KillLoot {
            race: NonZeroU32::new(81),
            corpse_items: vec![AnalyserItemCount {
                item_type: NonZeroU32::new(coin).ok_or("item")?,
                count: NonZeroU16::new(3).ok_or("count")?,
            }],
            gold: 0,
        }],
    );
    select(&mut app, Tool::LootTracker)?;
    app.update();
    let world = app.world_mut();
    let row = world
        .query::<(Entity, &drop_rows::Row)>()
        .iter(world)
        .find_map(|(entity, row)| (row.0 == coin).then_some(entity))
        .ok_or("the tracked item")?;
    assert_eq!(pictures_in(&app, row), [3031]);
    assert_eq!(
        texts_in(&app, row),
        [
            format!("Item #{coin}"),
            "Loot drops: 3".to_owned(),
            "Creature Race #81 (3)".to_owned(),
        ]
    );
    Ok(())
}
