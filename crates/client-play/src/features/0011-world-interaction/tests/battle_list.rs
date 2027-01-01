//! A creature of the battle list: its menu, its look and the bar over it.
use super::*;

#[test]
fn battle_list_look_sends_the_visible_creature_position() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, false);
    let entity = battle_list_creature(oteryn_session::EntityDetail::Actor {
        direction: StepDirection::South,
        appearance_ref: 1,
        health_percent: 75,
    });
    let view = view()?.with_entities(vec![entity])?;
    let menu = view
        .creature_context(entity.entity, &link)
        .ok_or("creature menu")?;
    assert!(view.world_context_choose(&link, &menu, Action::Look));
    let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()? else {
        return Err("look command".into());
    };
    assert_eq!(
        command.selection.map(|selection| selection.position),
        Some(entity.position)
    );
    Ok(())
}

pub(super) fn battle_list_creature(detail: oteryn_session::EntityDetail) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 101,
            y: 200,
            floor: 0,
        },
        detail,
    }
}

#[test]
fn battle_list_and_health_bar_accept_actors_with_icons() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    outbox.world_context_initialize(true, false);
    let entity = battle_list_creature(oteryn_session::EntityDetail::ActorWithIcons {
        direction: StepDirection::South,
        appearance_ref: 1,
        health_percent: 75,
        icons: Default::default(),
    });
    let view = view()?.with_entities(vec![entity])?;
    assert!(view.creature_context(entity.entity, &link).is_some());
    assert!(
        view.creature_health_bars()
            .iter()
            .any(|bar| bar.health == 75)
    );
    Ok(())
}

/// The size of the creature information goes on top of the scale of the interface.
#[test]
fn the_bar_over_a_creature_has_the_chosen_size() -> Result<(), Box<dyn std::error::Error>> {
    let entity = battle_list_creature(oteryn_session::EntityDetail::ActorWithIcons {
        direction: StepDirection::South,
        appearance_ref: 1,
        health_percent: 75,
        icons: Default::default(),
    });
    let mut view = view()?.with_entities(vec![entity])?;
    let width = |view: &PlayView| {
        view.creature_health_bars()
            .iter()
            .find(|bar| bar.health == 75)
            .map(|bar| bar.width)
            .ok_or("bar")
    };
    let usual = width(&view)?;
    let mut preferences = view.preferences().clone();
    preferences.creature_info_scale = 200;
    view.set_preferences(preferences)
        .map_err(|error| format!("{error:?}"))?;
    let large = width(&view)?;
    assert!(large > usual * 1.5, "{usual} became {large}");
    // A large interface leaves room for the choice.
    let mut preferences = view.preferences().clone();
    preferences.interface_scale = 200;
    view.set_preferences(preferences)
        .map_err(|error| format!("{error:?}"))?;
    let largest = width(&view)?;
    assert!(largest > large * 1.5, "{large} became {largest}");
    Ok(())
}
