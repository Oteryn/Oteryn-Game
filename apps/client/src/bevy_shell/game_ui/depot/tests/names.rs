//! What a player reads and sees in a row of the depot.
use super::*;
use oteryn_client_ui::localization::{Language, with_language};

fn row(app: &mut App, caption: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
}

#[test]
fn a_stored_stack_shows_its_picture_and_the_name_the_server_told() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    outbox.bevy_depot_result(Some(reply()));
    app.update();
    let unnamed = stack(" — withdraw stack");
    let button = row(&mut app, &unnamed).ok_or("the stack without a name")?;
    let picture = crate::play::PlayLink::definition_appearance(9).ok_or("picture")?;
    assert_eq!(item_facts::pictures_in(&app, button), [picture]);

    outbox.bevy_item_named(9, "magic plate armor");
    app.update();
    assert!(row(&mut app, "magic plate armor ×3 — withdraw stack").is_some());
    assert!(row(&mut app, &unnamed).is_none());
    Ok(())
}

#[test]
fn a_polish_player_reads_the_depot_in_polish() -> TestResult {
    with_language(Language::Pl, || {
        let (mut app, _commands, outbox) = fixture()?;
        outbox.bevy_item_named(9, "magic plate armor");
        outbox.bevy_depot_result(Some(reply()));
        app.update();
        for caption in ["magic plate armor ×3 — wyjmij wszystko", "Skrytka 17"] {
            assert!(row(&mut app, caption).is_some(), "{caption}");
        }
        for english in ["Box 17", "Local depot", "Close (Esc)"] {
            assert!(row(&mut app, english).is_none(), "{english}");
        }
        Ok(())
    })
}
