//! The sizes of Tibia's own windows for an inspected item and an inspected player.
use super::{
    batch24_player::{TARGET, control, expect_request},
    *,
};
use crate::bevy_shell::{
    click_harness::{Client, actor, scenario, show_actors},
    game_ui::market::tests::window_sizes::{SCREENS, measures, place, texts_fit},
};
use oteryn_renderer::TileCoord;
use oteryn_session::EntityKind;

fn client(screen: [u32; 2]) -> Result<Client, Box<dyn std::error::Error>> {
    let target = actor(EntityKind::Player, TARGET, "Partner", [101, 100]);
    Client::new(screen, |owner, _| {
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .bevy_item_details_selected(true);
        show_actors(owner, vec![target])
    })
}

/// The distances of the footer and the text to the window's edges and to each other.
fn edges(app: &mut App) -> TestResult {
    let window = place(app, "inspect.window")?;
    let text = place(app, "inspect.text")?;
    let footer = place(app, "inspect.footer")?;
    for (what, found, wanted) in [
        ("the right edge", window.max.x - text.max.x, 16.),
        ("the left edge", footer.min.x - window.min.x, 16.),
        ("above the footer", footer.min.y - text.max.y, 22.),
        ("the bottom edge", window.max.y - footer.max.y, 16.),
    ] {
        assert!((found - wanted).abs() <= 1., "{what}: {found}");
    }
    Ok(())
}

#[test]
fn an_item_has_the_window_of_the_original() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            let mut client = client(screen)?;
            client.link()?.inspection_set_open(true);
            assert!(client.link()?.inspect(Request::Item(7.try_into()?)));
            client.command("inspection", |command| {
                matches!(&command, PlayCommand::ServerMechanic(command) if command.capability == 132)
                    .then_some(())
            })?;
            response(client.link()?, &reply("Steel Helmet"))?;
            client.wait("the item", |app| place(app, "inspect.text").is_ok())?;
            client.app.update();
            let app = &mut client.app;
            measures(app, "inspect.window", [482., 308.])?;
            measures(app, "inspect.picture", [66., 66.])?;
            measures(app, "inspect.text", [450., 150.])?;
            measures(app, "inspect.footer", [450., 20.])?;
            edges(app)?;
            texts_fit(app, "inspect.window")?;
        }
        Ok(())
    })
}

#[test]
fn a_player_has_the_window_and_the_body_of_the_original() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            let mut client = client(screen)?;
            client.right_click_tile(TileCoord::new(101, 100))?;
            client.choose("Inspect")?;
            expect_request(&mut client)?;
            let mut equipment = reply("Steel Helmet");
            equipment.items = [(1, "Steel Helmet"), (4, "Spike Sword")]
                .map(|(slot, name)| InspectedItem {
                    slot,
                    definition_ref: 40 + u32::from(slot),
                    count: 1,
                    tier: 0,
                    name: name.into(),
                    attributes: vec![("Attack".into(), "6".into())],
                })
                .into();
            response(client.link()?, &equipment)?;
            client.wait("the wide window", |app| {
                measures(app, "inspect.window", [700., 404.]).is_ok()
            })?;
            let app = &mut client.app;
            measures(app, "inspect.body", [208., 279.])?;
            measures(app, "inspect.text", [450., 296.])?;
            edges(app)?;
            // The weapon stands left of the middle column, 71 and 36 below the helmet.
            let helmet = control(app, Kind::Select(0)).ok_or("the helmet")?;
            let sword = control(app, Kind::Select(1)).ok_or("the sword")?;
            let centre = |entity| {
                app.world()
                    .get::<bevy::ui::UiGlobalTransform>(entity)
                    .map(|place| place.translation)
                    .ok_or("a slot has no place")
            };
            let scale = app
                .world()
                .get::<ComputedNode>(helmet)
                .ok_or("a slot has no size")?
                .inverse_scale_factor();
            let step = (centre(sword)? - centre(helmet)?) * scale;
            assert!(
                (step - Vec2::new(-71., 107.)).abs().max_element() <= 1.,
                "{step}"
            );
            texts_fit(app, "inspect.window")?;
        }
        Ok(())
    })
}
