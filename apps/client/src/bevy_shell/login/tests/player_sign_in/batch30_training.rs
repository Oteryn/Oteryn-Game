//! The player marks two of the three characters on the list and trains them: only the marked
//! ones are used, the first one enters the game, and the training window names that one.
use super::*;

const ARI: &str = "01890a5d-ac96-774b-bcce-b302099a8058";

fn picker(app: &mut App, id: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &PickerControl)>()
        .iter(world)
        .find_map(|(entity, control)| (control.id == id).then_some(entity))
}

/// Waits for the character list; the sign-in answer may take longer than a click.
fn wait_characters(client: &mut Client) -> TestResult {
    let end = Instant::now() + DEADLINE;
    while picker(&mut client.app, "selection.row.2").is_none() {
        if Instant::now() >= end {
            let owner = client.app.world().non_send::<HostOwner>();
            return Err(format!("no character list: {}", owner.status).into());
        }
        choose_topology(client)?;
        client.app.update();
        std::thread::yield_now();
    }
    Ok(())
}

/// The names of the characters whose row reads "Trening".
fn marked(app: &mut App) -> Vec<String> {
    let mut names = Vec::new();
    for (index, name) in ["Ari", "Bo", "Cy"].into_iter().enumerate() {
        let Some(row) = picker(app, &format!("selection.row.{index}")) else {
            continue;
        };
        let world = app.world_mut();
        let mut texts = Vec::new();
        let mut open = vec![row];
        while let Some(entity) = open.pop() {
            if let Some(children) = world.get::<Children>(entity) {
                open.extend(children.iter());
            }
            if let Some(text) = world.get::<Text>(entity) {
                texts.push(text.0.clone());
            }
        }
        let has = |wanted: &str| texts.iter().any(|text| text == wanted);
        if has(name) && has("Trening") {
            names.push(name.to_owned());
        }
    }
    names
}

fn press_picker(client: &mut Client, id: &str) -> TestResult {
    client.click(id, |app| picker(app, id))
}

#[test]
fn only_the_marked_characters_are_trained_and_the_window_names_the_one_in_the_game() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let saved = LoginSettings {
            character_id: String::new(),
            ..settings(&stack, &stack)
        };
        let mut client = login_screen(root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_characters(&mut client)?;
        press_picker(&mut client, "selection.more")?;

        // Ari is marked by mistake and taken off again.
        for (row, expected) in [
            (0, vec!["Ari"]),
            (1, vec!["Ari", "Bo"]),
            (2, vec!["Ari", "Bo", "Cy"]),
            (0, vec!["Bo", "Cy"]),
        ] {
            press_picker(&mut client, &format!("selection.row.{row}"))?;
            press_picker(&mut client, "selection.training.mark")?;
            client.wait("the marks of the list", |app| marked(app) == expected)?;
        }
        let batch = "Trenuj wybrane (2)";
        client.click(batch, |app| button_captioned(app, batch))?;

        wait_playing(&mut client)?;
        assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 1));
        let requests = stack.requests();
        let admission = requests
            .iter()
            .find(|line| line.starts_with(ADMISSION))
            .ok_or("no admission")?;
        assert!(admission.contains(CHARACTER), "{admission}");
        assert!(!admission.contains(ARI), "{admission}");
        client.wait("the name of the character in training", |app| {
            let world = app.world_mut();
            world
                .query::<(&Text, &InheritedVisibility)>()
                .iter(world)
                .any(|(text, visible)| {
                    visible.get() && text.0.contains("Character: Bo; 1 remaining.")
                })
        })?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
