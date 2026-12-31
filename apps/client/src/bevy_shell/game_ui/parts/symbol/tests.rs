
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, write};

const ART: [Art; 2] = [
    Art::new("images/on.png", 58, 45),
    Art::new("images/off.png", 58, 45),
];

fn button(app: &mut App) -> [Entity; 2] {
    let world = app.world_mut();
    let symbol = Symbol {
        pictures: ART,
        size: [64., 56.],
        hover: "Reroll".into(),
    };
    let button = world
        .spawn((
            Node {
                width: px(195.),
                ..default()
            },
            symbol,
        ))
        .id();
    let words = world
        .spawn((Text::new("Reroll"), Node::default(), ChildOf(button)))
        .id();
    [button, words]
}

#[test]
fn a_symbol_takes_the_place_of_the_words_and_follows_the_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in ART {
        write(folder.path(), art)?;
    }
    let mut app = App::new();
    app.insert_resource(LocalArt::at(folder.path()))
        .insert_resource(Assets::<Image>::default());
    pictures(&mut app);
    let [button, words] = button(&mut app);
    app.world_mut()
        .entity_mut(button)
        .insert(InteractionDisabled);
    app.update();
    assert_eq!(local::probe::cells(&mut app, ART[1]).len(), 1);
    assert!(app.world().get::<HoverText>(button).is_some());
    assert_eq!(
        app.world().get::<Node>(words).ok_or("words")?.display,
        Display::None
    );
    app.world_mut()
        .entity_mut(button)
        .remove::<InteractionDisabled>();
    app.update();
    assert!(local::probe::cells(&mut app, ART[1]).is_empty());
    assert_eq!(local::probe::cells(&mut app, ART[0]).len(), 1);
    Ok(())
}

#[test]
fn half_a_symbol_keeps_the_words() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), ART[0])?;
    let mut app = App::new();
    app.insert_resource(LocalArt::at(folder.path()))
        .insert_resource(Assets::<Image>::default());
    pictures(&mut app);
    let [button, words] = button(&mut app);
    app.update();
    let world = app.world();
    let node = world.get::<Node>(button).ok_or("button")?;
    assert_eq!(node.width, px(195.));
    assert_eq!(
        world.get::<Node>(words).ok_or("words")?.display,
        Display::Flex
    );
    assert!(world.get::<HoverText>(button).is_none());
    Ok(())
}
