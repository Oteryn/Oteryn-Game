//! Buttons that show a picture of the player's own folder in place of their words.
use super::{local::Wanted, *};
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::ui::InteractionDisabled;

/// The usable and the unusable picture of a button and the button's size with them. The words
/// move to the hover text. Without both pictures the button keeps its caption and size.
#[derive(Component, Clone, Debug)]
pub(in crate::bevy_shell::game_ui) struct Symbol {
    pub pictures: [Art; 2],
    pub size: [f32; 2],
    pub hover: String,
}

#[derive(Component)]
pub(super) struct Shown([Handle<Image>; 2]);

type Words<'w, 's> = Query<
    'w,
    's,
    &'static mut Node,
    (
        Or<(With<Text>, With<Wanted>, With<ImageNode>)>,
        Without<Symbol>,
        Without<source::Frame>,
    ),
>;

pub(super) fn resolve(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut buttons: Query<(Entity, &Symbol, &mut Node, &Children), Added<Symbol>>,
    mut words: Words,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, symbol, mut node, children) in &mut buttons {
        let [usable, unusable] = symbol.pictures;
        let Some(pictures) = local.pair(&mut images, usable, unusable) else {
            continue;
        };
        node.width = px(symbol.size[0]);
        node.height = px(symbol.size[1]);
        node.min_height = Val::Auto;
        node.padding = UiRect::ZERO;
        node.justify_content = JustifyContent::Center;
        node.align_items = AlignItems::Center;
        for child in children {
            if let Ok(mut word) = words.get_mut(*child) {
                word.display = Display::None;
            }
        }
        commands
            .entity(entity)
            .try_insert(HoverText(symbol.hover.clone()));
        commands.spawn((
            ImageNode::new(pictures[0].clone()),
            Shown(pictures),
            Node {
                width: px(usable.width as f32),
                height: px(usable.height as f32),
                flex_shrink: 0.,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(entity),
        ));
    }
}

/// A button may lose or regain its use while it is shown.
pub(super) fn states(
    disabled: Query<(), With<InteractionDisabled>>,
    mut shown: Query<(&ChildOf, &Shown, &mut ImageNode)>,
) {
    for (button, Shown(pictures), mut image) in &mut shown {
        let next = &pictures[usize::from(disabled.contains(button.parent()))];
        if image.image != *next {
            image.image = next.clone();
        }
    }
}

#[cfg(test)]
mod tests {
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
}
