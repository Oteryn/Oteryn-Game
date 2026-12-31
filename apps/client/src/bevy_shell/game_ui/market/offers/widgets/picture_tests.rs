
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

#[test]
fn a_sum_ends_with_the_gold_coin_of_the_player() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), COIN.art)?;
        }
        let (mut app, skins) = window_app(folder.path());
        parts::draw_pictures(&mut app);
        let parent = app.world_mut().spawn(Node::default()).id();
        let line = sum(
            &mut app.world_mut().commands(),
            &skins,
            parent,
            "Fee:",
            (Preview::Fee, Name::new("fee")),
        );
        app.world_mut().flush();
        app.update();
        let coins = cells(&app, line, COIN.art);
        assert_eq!(coins.len(), usize::from(present));
        let world = app.world();
        let children = world.get::<Children>(line).ok_or("no line")?;
        let last = children.last().ok_or("no coin")?;
        let node = world.get::<Node>(*last).ok_or("no node")?;
        assert_eq!(node.display != Display::None, present);
    }
    Ok(())
}
