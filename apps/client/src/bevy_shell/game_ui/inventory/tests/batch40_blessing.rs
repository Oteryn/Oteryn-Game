//! The Adventurer's Blessing turns the equipment slots yellow.
use super::*;
use crate::bevy_shell::game_ui::inventory::blessing::Veil;
use crate::combat_input::PlayCommand;
use bevy::asset::AssetPlugin;
use oteryn_client_runtime::{
    cyclopedia_character::protection::{Consumption, Forecast, Scenario},
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_session::skill_display::SkillDisplay;

fn forecast(adventurer: bool) -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
    Ok(GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: Forecast {
            observed_at_unix_ms: 12345,
            level: 12,
            experience: 10_000,
            regular_blessings: 0,
            twist: false,
            promotion_benefit: false,
            red_or_black: false,
            adventurer,
            pve: Scenario {
                experience_lost: 0,
                equipment_per_mille: 0,
                container_per_mille: 0,
                consumption: Consumption::Regular,
                amulet_consumed: false,
            },
            pvp: None,
        }
        .encode()
        .ok_or("forecast")?,
    })
}

/// The yellow slots a character of level 12 sees after the server's answer.
fn yellow_slots(adventurer: bool) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_cyclopedia_initialize(true, false, false);
    let display = SkillDisplay {
        level: 12,
        ..Default::default()
    };
    outbox.bevy_skill_display_fixture(&display.encode().ok_or("skills")?);
    inventory(&outbox, vec![]);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<super::super::super::shared::EquipmentWidget>()
    .insert_non_send(host(link)?)
    .add_systems(
        Startup,
        (
            super::super::super::super::ui::setup,
            super::super::super::setup,
        )
            .chain(),
    );
    install(&mut app);
    app.update();
    let mut roots = app
        .world_mut()
        .query_filtered::<&mut Node, With<super::super::super::GameRoot>>();
    for mut root in roots.iter_mut(app.world_mut()) {
        root.display = Display::Flex;
    }
    for _ in 0..3 {
        app.update();
    }
    let mut asked = 0;
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::Feature(command) = command
            && (command.capability, command.kind) == (199, 388)
            && command.payload == [131]
        {
            asked += 1;
        }
    }
    assert_eq!(asked, 1, "the client asks once, not every frame");
    outbox.bevy_cyclopedia_result(&forecast(adventurer)?);
    for _ in 0..3 {
        app.update();
    }
    let world = app.world_mut();
    let yellow = world.query::<&Veil>().iter(world).count();
    let slots = world
        .query::<&super::super::expiry::EquipmentCell>()
        .iter(world)
        .count();
    Ok((yellow, slots))
}

#[test]
fn the_adventurers_blessing_colours_every_equipment_slot() -> TestResult {
    let (yellow, slots) = yellow_slots(true)?;
    assert!(slots > 0);
    assert_eq!(yellow, slots);
    assert_eq!(yellow_slots(false)?.0, 0);
    Ok(())
}
