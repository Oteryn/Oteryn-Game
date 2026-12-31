
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, write};

#[test]
fn five_points_and_the_mark_replace_the_symbols_only_with_all_pictures() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        for art in POINT.into_iter().chain([SERENE[0]]) {
            write(folder.path(), art)?;
        }
        if present {
            write(folder.path(), SERENE[1])?;
        }
        let mut app = App::new();
        app.insert_resource(Assets::<Image>::default())
            .insert_resource(LocalArt::at(folder.path()))
            .add_systems(Update, attach);
        let row = app.world_mut().spawn((MonkRow, Node::default())).id();
        let symbol = app
            .world_mut()
            .spawn((HarmonyIcon, Node::default(), ChildOf(row)))
            .id();
        app.update();
        let hidden = app
            .world()
            .get::<Node>(symbol)
            .is_some_and(|node| node.display == Display::None);
        assert_eq!(hidden, present);
        // Before the first word of the server every point is empty.
        let count = |art| cells(&app, row, art).len();
        assert_eq!(count(POINT[1]), if present { 5 } else { 0 });
        assert_eq!(count(SERENE[1]), usize::from(present));
        let filled = app
            .world_mut()
            .query::<&Mark>()
            .iter(app.world())
            .filter(|mark| *mark.picture(3, true) == mark.pictures[0])
            .count();
        // Three points and the mark of serenity.
        assert_eq!(filled, if present { 4 } else { 0 });
    }
    Ok(())
}
