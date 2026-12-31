//! The help and settings buttons above the world choice of a sign-in: every entry opens what it
//! names, or is not offered.
use super::batch27_launcher::start_from_the_launcher;
use super::batch34_entry::{open_help, popup, press_popup, reads, visible};
use super::*;
use bevy::ui::InteractionDisabled;

/// The control of the world choice with this identifier.
fn picker(app: &mut App, id: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &PickerControl)>()
        .iter(world)
        .find_map(|(entity, control)| (control.id == id).then_some(entity))
}

fn wait_choice(client: &mut Client) -> TestResult {
    client.wait("the World and Channel choice", |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner.selection.topology_pending().is_some()
    })?;
    client.shown("the first channel", |app| {
        picker(app, "selection.channel.0")
    })?;
    Ok(())
}

#[test]
fn the_help_of_the_world_choice_offers_only_what_opens_there() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let saved = settings(&stack, &stack);
        let mut client = entry_screen(root, &saved)?;
        start_from_the_launcher(&mut client)?;
        wait_choice(&mut client)?;

        open_help(&mut client)?;
        press_popup(&mut client, "Jak wejść do gry")?;
        reads(&mut client, "Wybierz świat i kanał, a następnie postać.")?;
        assert!(popup(&mut client.app, "Podgląd światów").is_none());
        press_popup(&mut client, "×")?;
        press_popup(&mut client, "O kliencie")?;
        assert!(popup(&mut client.app, "Pomoc techniczna i konto").is_none());
        press_popup(&mut client, "Pomoc techniczna")?;
        let page = root.join("page");
        client.wait("the support page", |_| page.exists())?;
        assert_eq!(
            std::fs::read_to_string(&page)?,
            format!(
                "{}/pl/support/tickets",
                saved.platform_url.trim_end_matches('/')
            )
        );
        std::fs::remove_file(&page)?;

        open_help(&mut client)?;
        press_popup(&mut client, "Historia zmian")?;
        for _ in 0..3 {
            client.app.update();
        }
        reads(&mut client, "Kompaktowe okno")?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Escape, Key::Escape, state)?;
        }
        client.wait("the end of the change history", |app| {
            let world = app.world_mut();
            let texts: Vec<Entity> = world
                .query::<(Entity, &Text)>()
                .iter(world)
                .filter_map(|(entity, text)| text.0.contains("Kompaktowe okno").then_some(entity))
                .collect();
            !texts.into_iter().any(|text| visible(world, text))
        })?;
        assert!(
            client
                .app
                .world()
                .non_send::<HostOwner>()
                .selection
                .topology_pending()
                .is_some(),
            "Escape in the change history also cancelled the sign-in"
        );
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn two_clicks_on_a_channel_go_on_to_the_sign_in_page() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let mut client = login_screen(root, &settings(&stack, &stack))?;
        // A click counts as the second one however long the frames of the test take.
        client.app.insert_resource(bevy::picking::PickingSettings {
            multi_click_interval: DEADLINE,
            ..default()
        });
        let (sample, _) = client.shown("the sample world", |app| button_captioned(app, "Veyra"))?;
        let disabled = |client: &Client| {
            client
                .app
                .world()
                .get::<InteractionDisabled>(sample)
                .is_some()
        };
        assert!(!disabled(&client));
        click_login(&mut client)?;
        wait_choice(&mut client)?;
        // The sample worlds do not open during a sign-in, so their buttons are not offered.
        assert!(disabled(&client));
        for _ in 0..2 {
            client.click("the first channel", |app| {
                picker(app, "selection.channel.0")
            })?;
        }
        client.wait("the sign-in page", |_| root.join("page").exists())?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
