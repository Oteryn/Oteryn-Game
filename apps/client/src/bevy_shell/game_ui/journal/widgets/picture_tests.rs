use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

#[test]
fn a_completed_quest_shows_the_players_check_mark() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), DONE.art)?;
        }
        let (mut app, skins) = window_app(folder.path());
        parts::draw_pictures(&mut app);
        let list = app.world_mut().spawn(Node::default()).id();
        let quests = [true, false].map(|completed| model::Row {
            id: model::RowId::Quest(u32::from(completed)),
            label: "Quest".to_owned(),
            completed,
            selected: false,
            pinned: false,
            hidden: false,
        });
        let key = Key {
            generation: 1,
            tab: Tab::Quests,
        };
        rows(&mut app.world_mut().commands(), &skins, list, key, &quests);
        app.world_mut().flush();
        app.update();
        let children = app.world().get::<Children>(list).ok_or("no rows")?;
        let marks: Vec<_> = children
            .iter()
            .map(|row| cells(&app, row, DONE.art).len())
            .collect();
        assert_eq!(marks, [usize::from(present), 0]);
    }
    Ok(())
}
