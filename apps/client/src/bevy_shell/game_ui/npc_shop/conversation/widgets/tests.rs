
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

#[test]
fn known_words_show_their_cell_and_the_others_stay_text() -> TestResult {
    let strip = Sign::new("images/icons-npcdialog.png", 320, 32).picture;
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), strip)?;
        }
        let (mut app, skins) = window_app(folder.path());
        let row = app.world_mut().spawn(Node::default()).id();
        let actor = EntityRef {
            identity: [9; 16],
            generation: 2,
        };
        keywords(
            &mut app.world_mut().commands(),
            &skins,
            row,
            1,
            actor,
            &["quest", "yes", "bye"],
            &[],
        );
        app.world_mut().flush();
        app.update();
        let world = app.world();
        let buttons: Vec<Entity> = world
            .get::<Children>(row)
            .ok_or("no buttons")?
            .iter()
            .collect();
        let seen: Vec<_> = buttons
            .iter()
            .map(|button| {
                (
                    cells(&app, *button, strip),
                    world.get::<Node>(*button).map(|node| node.width),
                )
            })
            .collect();
        let cell = |x: f32| {
            if present {
                (vec![Rect::new(x, 0., x + 32., 32.)], Some(px(35.)))
            } else {
                (Vec::new(), Some(auto()))
            }
        };
        let word = (Vec::new(), Some(auto()));
        assert_eq!(seen, [word, cell(224.), cell(288.)]);
    }
    Ok(())
}
