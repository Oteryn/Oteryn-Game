//! What an answer or a busy owner must not lose: the typed search, scroll and the first query.
use super::*;

fn refuse(outbox: &crate::play::Outbox, command: &FeatureCommand) {
    outbox.bevy_bestiary_result(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );
}

fn field(app: &mut App) -> Result<Entity> {
    let world = app.world_mut();
    Ok(world
        .query_filtered::<Entity, With<CreatureSearch>>()
        .single(world)?)
}

fn text(app: &App, field: Entity) -> Result<String> {
    let editor = app.world().get::<EditableText>(field).ok_or("editor")?;
    Ok(editor.value().to_string())
}

#[test]
fn opening_while_a_request_is_pending_still_queries_progress() -> Result {
    let mut fixture = Fixture::new()?;
    fixture.link()?.bestiary_detail_request(7);
    let mut queried = false;
    for _ in 0..6 {
        fixture.app.update();
        while let Ok(PlayCommand::Feature(sent)) = fixture.receiver.try_recv() {
            queried |= progression::decode_charm_progression_request(&sent.payload).is_ok();
            refuse(&fixture.outbox, &sent);
        }
    }
    assert!(queried, "the progress query was never sent");
    Ok(())
}

#[test]
fn typed_search_and_its_focus_survive_a_reply() -> Result {
    let mut fixture = Fixture::new()?;
    fixture.app.update();
    let editor = field(&mut fixture.app)?;
    let world = fixture.app.world_mut();
    world
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .editor_mut()
        .set_text("drag");
    world
        .resource_mut::<InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    fixture.settle(&Book::new(12)?)?;
    assert!(
        line(&mut fixture.app, "Amphibic"),
        "the replies changed the page"
    );
    assert_eq!(field(&mut fixture.app)?, editor);
    assert_eq!(text(&fixture.app, editor)?, "drag");
    let focus = fixture.app.world().resource::<InputFocus>().get();
    assert_eq!(focus, Some(editor));
    Ok(())
}

/// The remembered scroll positions of the window.
fn scrolls(app: &mut App) -> Vec<(&'static str, u32)> {
    let world = app.world_mut();
    world
        .query::<&crate::bevy_shell::game_ui::dialog::RememberScroll>()
        .iter(world)
        .map(|scroll| (scroll.0, scroll.1))
        .collect()
}

#[test]
fn window_body_keeps_its_scroll_position() -> Result {
    let book = Book::new(30)?;
    let mut fixture = Fixture::new()?;
    fixture.settle(&book)?;
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    fixture.go(&Act::Creature(9), &book)?;
    assert_eq!(scrolls(&mut fixture.app), [("bestiary_loot", 9)]);
    Ok(())
}

#[test]
fn another_catalogue_page_has_its_own_scroll_position() -> Result {
    let (mut fixture, book) = charms((1, None, 200), None)?;
    let major = scrolls(&mut fixture.app);
    assert!(major.contains(&("bestiary_charms", 0)));
    fixture.go(&Act::Kind { minor: true }, &book)?;
    let minor = scrolls(&mut fixture.app);
    assert!(minor.contains(&("bestiary_charms", 1)));
    Ok(())
}

#[test]
fn a_submitted_search_is_not_kept_as_a_draft_when_it_ends() -> Result {
    let book = Book::new(12)?;
    let mut fixture = Fixture::new()?;
    fixture.settle(&book)?;
    let editor = field(&mut fixture.app)?;
    *fixture
        .app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")? = EditableText::new("a");
    fixture.app.update();
    // Toad and Salamander are found, neither of them known.
    fixture.go(&Act::Find, &book)?;
    assert_eq!(labels(&mut fixture.app).matches("Unknown").count(), 2);
    assert_eq!(text(&fixture.app, editor)?, "");
    assert!(!enabled(&mut fixture.app, &Act::Find));
    Ok(())
}

#[test]
fn a_charm_reset_without_enough_gold_says_so_and_keeps_the_charms() -> Result {
    use progression::{
        CharmProgressionAction as Action, CharmProgressionOutcome as Outcome,
        CharmRemoveDisposition as Removed,
    };
    let (mut fixture, _) = charms((1, Some(9), 200), Some(7))?;
    // The character level sets the shown fee.
    fixture.outbox.bevy_hud_skills_fixture()?;
    fixture.app.update();
    for text in ["200", "Frog"] {
        assert!(line(&mut fixture.app, text));
    }
    click(&mut fixture.app, &Act::Ask(Question::ResetAll))?;
    fixture.app.update();
    assert!(labels(&mut fixture.app).contains("This will cost you 100,000 gold?"));
    reply(&mut fixture.app, "Yes")?;
    let refused = charm_reply(
        Outcome::ResetAll(Removed::NotEnoughGold),
        0,
        (1, Some(9), 200),
        Some(7),
    )?;
    assert_eq!(acted(&mut fixture, refused)?, Action::ResetAll);
    let shown = labels(&mut fixture.app);
    assert!(shown.contains("You do not have enough gold to pay the charm assignment fee."));
    assert!(!shown.contains("All charm assignments reset."));
    for text in ["200", "Frog"] {
        assert!(line(&mut fixture.app, text));
    }
    Ok(())
}

/// The kills are asked for again, and why they are missing stays readable while the rest loads.
#[test]
fn a_refused_progress_read_stays_visible_and_is_repeated() -> Result {
    let book = Book::new(12)?;
    let mut fixture = Fixture::new()?;
    let refused = "The server refused the charm request";
    let mut asked = 0;
    for _ in 0..16 {
        fixture.app.update();
        while let Ok(PlayCommand::Feature(sent)) = fixture.receiver.try_recv() {
            if progression::decode_charm_progression_request(&sent.payload).is_ok() {
                asked += 1;
                refuse(&fixture.outbox, &sent);
            } else if (sent.capability, sent.kind) == (67, 84) {
                fixture.result(&sent, book.answer(&sent.payload)?);
            }
        }
    }
    assert_eq!(asked, 2, "once more, and then no more on its own");
    assert!(line(&mut fixture.app, refused));
    assert!(line(&mut fixture.app, "Known: 0"));
    // The player goes on, and the server answers now.
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    assert!(!line(&mut fixture.app, refused));
    assert!(line(&mut fixture.app, "Frog"));
    Ok(())
}

/// The page holds only the first part of the loot, so the part refused once is asked for again.
#[test]
fn a_refused_part_of_the_loot_is_asked_for_again() -> Result {
    let mut book = Book::new(30)?;
    book.parts = 1;
    let mut fixture = Fixture::new()?;
    fixture.settle(&book)?;
    fixture.go(&Act::Category("Amphibic".into()), &book)?;
    click(&mut fixture.app, &Act::Creature(9))?;
    let mut sent = Vec::new();
    for _ in 0..16 {
        fixture.app.update();
        while let Ok(PlayCommand::Feature(command)) = fixture.receiver.try_recv() {
            let part = pages(std::slice::from_ref(&command));
            if part == [(9, 1)] && !sent.contains(&(9, 1)) {
                refuse(&fixture.outbox, &command);
            } else if (command.capability, command.kind) == (67, 84) {
                fixture.result(&command, book.answer(&command.payload)?);
            }
            sent.extend(part);
        }
    }
    assert_eq!(sent, [(9, 0), (9, 1), (9, 1)]);
    let hint = hints(&mut fixture.app);
    assert_eq!(hint.matches("Gold coin (1-2)").count(), 2, "{hint}");
    Ok(())
}
