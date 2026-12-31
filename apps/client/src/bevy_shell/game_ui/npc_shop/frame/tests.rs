
use super::*;
use crate::bevy_shell::{
    game_ui::parts::draw_pictures,
    local_art::tests::{TestResult, cells, window_app, write},
};

#[test]
fn the_podium_and_the_ribbon_come_from_the_folder_of_the_player() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), PODIUM.art)?;
            write(folder.path(), RIBBON.art)?;
        }
        let (mut app, skins) = window_app(folder.path());
        draw_pictures(&mut app);
        let panel = app.world_mut().spawn(Node::default()).id();
        build(&mut app.world_mut().commands(), &skins, panel, 1, true);
        app.world_mut().flush();
        app.update();
        let drawn = [PODIUM.art, RIBBON.art].map(|art| cells(&app, panel, art));
        let expected = if present {
            [
                vec![Rect::new(0., 0., 65., 67.)],
                vec![Rect::new(16., 0., 186., 27.)],
            ]
        } else {
            [Vec::new(), Vec::new()]
        };
        assert_eq!(drawn, expected);
    }
    Ok(())
}

#[test]
fn the_ground_around_the_outfit_is_clear() {
    let pixels = vec![32, 32, 32, 32, 9, 8, 7, 40];
    assert_eq!(cut_out(pixels), [0, 0, 0, 0, 9, 8, 7, 255]);
}
