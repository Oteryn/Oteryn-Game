//! The five vocation cards: a picture, the words below its name and a sheet that slides up.
use super::popup::{over, start_button};
use super::vocation::{Choice, State, activate};
use crate::bevy_shell::{
    game_ui::{
        parts::{HoverText, Picture, picture},
        spell_art,
    },
    local_art::{Art, skin::Dress},
    owner::HostOwner,
    ui::{Skins, sheet},
};
use bevy::{picking::hover::Hovered, prelude::*, ui::InteractionDisabled};
use oteryn_client_ui::{lfmt, localization::tr, tr};
use oteryn_client_ui_bevy as source;

/// The sheet with the examples, and the height of the card inside its frame.
const SHEET: Art = Art::new("images/tutorial/backdrop-vocationinfo.png", 179, 227);
const SPELL: Art = Art::new("images/tutorial/border-vocationinfo-spells.png", 40, 40);
const HEIGHT: f32 = 359.;
/// How long the sheet needs to slide up and back, in seconds.
const UP: f32 = 0.3;
const DOWN: f32 = 0.1;

/// The card of this vocation.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card(pub u8);
/// The example equipment on the card of this vocation.
#[derive(Component)]
pub struct Gear(pub u8);
/// A part of the card of this vocation that its hover changes.
#[derive(Component)]
pub(super) struct Part {
    vocation: u8,
    kind: Kind,
}
enum Kind {
    Shade,
    Sheet,
    Edge,
}
/// The place of the buttons, and whether they ask to confirm.
#[derive(Component)]
pub(super) struct Buttons {
    vocation: u8,
    title: &'static str,
    confirming: Option<bool>,
}

/// The picture, the banner, what the vocation is in a fight and what it fights with.
fn look(vocation: u8) -> Option<(Art, Art, [&'static str; 2])> {
    let card = |file| Art::new(file, 179, 359);
    Some(match vocation {
        1 => (
            card("images/tutorial/backdrop_knight.png"),
            Art::new("images/tutorial/banner_vocation_knight.png", 168, 57),
            [tr!("Resilient Melee Fighter"), tr!("Sword, Axe and Club")],
        ),
        2 => (
            card("images/tutorial/backdrop_sorcerer.png"),
            Art::new("images/tutorial/banner_vocation_sorcerer.png", 168, 51),
            [
                tr!("Destructive Magic User"),
                tr!("Fire, Energy and Death Magic"),
            ],
        ),
        3 => (
            card("images/tutorial/backdrop_druid.png"),
            Art::new("images/tutorial/banner_vocation_druid.png", 168, 55),
            [
                tr!("Supportive Magic User"),
                tr!("Ice, Earth and Healing Magic"),
            ],
        ),
        4 => (
            card("images/tutorial/backdrop_paladin.png"),
            Art::new("images/tutorial/banner_vocation_paladin.png", 171, 56),
            [
                tr!("Ranged All-Rounder"),
                tr!("Bow, Crossbow and Holy Magic"),
            ],
        ),
        5 => (
            card("images/tutorial/backdrop_monk.png"),
            Art::new("images/tutorial/banner_vocation_monk.png", 178, 54),
            [
                tr!("Melee All-Rounder"),
                tr!("Fist Fighting and Healing Magic"),
            ],
        ),
        _ => return None,
    })
}

/// Examples of what the vocation wears later; not the kit it starts with.
pub const fn example_gear(vocation: u8) -> [u32; 6] {
    match vocation {
        1 => [34155, 3344, 39157, 3419, 28715, 44621],
        2 => [3071, 39162, 20089, 31582, 8039, 3155],
        3 => [8084, 36674, 39154, 36671, 31578, 3165],
        4 => [47371, 8023, 36666, 39149, 32628, 35901],
        _ => [50161, 50170, 50239, 50274, 50260, 50184],
    }
}

pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    assets: &AssetServer,
    list: Entity,
    (vocation, title): (u8, &'static str),
    slide: f32,
) {
    let (Some((back, banner, words)), Some(spells)) =
        (look(vocation), spell_art::vocation_spells(vocation))
    else {
        return;
    };
    let card = commands
        .spawn((
            Card(vocation),
            Hovered::default(),
            Pickable::default(),
            sheet::named("tutorial.card"),
            source::frame(skins.inset.clone(), [1.; 4]),
            ChildOf(list),
        ))
        .id();
    // The sheet waits below this room, which cuts it off.
    let card = commands
        .spawn((sheet::named("tutorial.card.room"), ChildOf(card)))
        .id();
    commands.spawn((
        sheet::named("tutorial.card.back"),
        sheet::background("tutorial.card.back"),
        Dress::Back(back),
        Pickable::IGNORE,
        ChildOf(card),
    ));
    commands.spawn((
        part(vocation, Kind::Shade),
        sheet::named("tutorial.card.shade"),
        sheet::background("tutorial.card.shade"),
        Pickable::IGNORE,
        ChildOf(card),
    ));
    let name = commands
        .spawn((
            sheet::named("tutorial.card.banner"),
            Pickable::IGNORE,
            ChildOf(card),
        ))
        .id();
    let fallback = commands
        .spawn((
            source::text(tr(title), source::font(skins.font.clone(), false)),
            ChildOf(name),
        ))
        .id();
    over(commands, name, banner, fallback);
    for (words, rule) in words
        .into_iter()
        .zip(["tutorial.card.role", "tutorial.card.skills"])
    {
        commands
            .spawn((
                source::text(words, source::font(skins.font.clone(), false)),
                sheet::named(rule),
                ChildOf(card),
            ))
            .try_insert((
                sheet::text_color(rule),
                TextLayout::justify(Justify::Center),
            ));
    }
    let examples = commands
        .spawn((
            part(vocation, Kind::Sheet),
            sheet::styled(
                "tutorial.card.sheet",
                Node {
                    top: px(sheet_top(slide)),
                    ..default()
                },
            ),
            sheet::background("tutorial.card.sheet"),
            Dress::Back(SHEET),
            ChildOf(card),
        ))
        .id();
    let row = commands
        .spawn((sheet::named("tutorial.card.spells"), ChildOf(examples)))
        .id();
    for (spell, cell) in spells {
        let frame = commands
            .spawn((
                sheet::named("tutorial.card.spell"),
                Dress::Back(SPELL),
                HoverText(spell.to_owned()),
                ChildOf(row),
            ))
            .id();
        commands.spawn((
            spell_art::image(assets, cell),
            sheet::named("tutorial.vocation.spell"),
            Pickable::IGNORE,
            ChildOf(frame),
        ));
    }
    let gear = commands
        .spawn((
            Gear(vocation),
            sheet::named("tutorial.card.gear"),
            ChildOf(examples),
        ))
        .id();
    for item in example_gear(vocation) {
        let item = Picture::item_key(&format!("oteryn:item.tibia.i{item}"), 1);
        picture(commands, skins, gear, &item, 32.);
    }
    commands.spawn((
        Buttons {
            vocation,
            title,
            confirming: None,
        },
        sheet::named("tutorial.card.buttons"),
        Pickable::IGNORE,
        ChildOf(card),
    ));
    commands.spawn((
        part(vocation, Kind::Edge),
        sheet::named("tutorial.card.edge"),
        sheet::border_color("tutorial.card.edge"),
        Visibility::Hidden,
        Pickable::IGNORE,
        ZIndex(2),
        ChildOf(card),
    ));
}

fn part(vocation: u8, kind: Kind) -> Part {
    Part { vocation, kind }
}

fn sheet_top(slide: f32) -> f32 {
    HEIGHT - SHEET.height as f32 * slide
}

/// The card under the pointer is bright and shows its sheet; a card that the pointer leaves
/// forgets that it was selected.
pub(super) fn hover(
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
    cards: Query<(&Card, &Hovered)>,
    mut parts: Query<(&Part, &mut Node, &mut Visibility)>,
) {
    let over = cards
        .iter()
        .find_map(|(card, hovered)| hovered.0.then_some(card.0));
    if state.over != over {
        if state.over.is_some() && state.over == state.preview {
            state.preview = None;
        }
        state.over = over;
    }
    for (card, _) in &cards {
        let Some(slide) = state.slides.get_mut(usize::from(card.0)) else {
            continue;
        };
        let step = if over == Some(card.0) {
            time.delta_secs() / UP
        } else {
            -time.delta_secs() / DOWN
        };
        *slide = (*slide + step).clamp(0., 1.);
    }
    for (part, mut node, mut visibility) in &mut parts {
        let lit = over == Some(part.vocation);
        let shown = match part.kind {
            Kind::Sheet => {
                let slide = state.slides.get(usize::from(part.vocation)).copied();
                let top = px(sheet_top(slide.unwrap_or_default()));
                if node.top != top {
                    node.top = top;
                }
                continue;
            }
            Kind::Shade => !lit,
            Kind::Edge => lit,
        };
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// The buttons of a card: Select, and after it Confirm below the used Select.
pub(super) fn choose(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut places: Query<(Entity, &mut Buttons)>,
) {
    for (place, mut buttons) in &mut places {
        let confirming = state.preview == Some(buttons.vocation);
        if buttons.confirming == Some(confirming) {
            continue;
        }
        buttons.confirming = Some(confirming);
        commands.entity(place).despawn_related::<Children>();
        let select = lfmt!("Select {}", tr(buttons.title));
        let (button, name) = if confirming {
            let used = commands
                .spawn((sheet::named("tutorial.card.used"), ChildOf(place)))
                .id();
            let used = commands
                .spawn((
                    source::button(skins.buttons.clone(), 108.),
                    InteractionDisabled,
                    ChildOf(used),
                ))
                .id();
            commands.spawn((
                source::button_caption(select, skins.font.clone()),
                ChildOf(used),
            ));
            let confirm = start_button(&mut commands, &skins, place, tr!("Confirm"), [30., 10.]);
            (confirm, "Confirm vocation")
        } else {
            let select = start_button(&mut commands, &skins, place, &select, [30., 45.]);
            (select, "Select vocation")
        };
        commands
            .entity(button)
            .try_insert((
                Name::new(name),
                Choice {
                    generation: owner.generation(),
                    id: buttons.vocation,
                    confirming,
                },
            ))
            .observe(activate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_has_a_picture() {
        for vocation in 1..=5 {
            assert!(look(vocation).is_some());
            for item in example_gear(vocation) {
                let picture = Picture::item_key(&format!("oteryn:item.tibia.i{item}"), 1);
                assert!(matches!(picture, Picture::Item { .. }), "{item}");
            }
        }
        assert!(look(0).is_none() && look(6).is_none());
    }

    #[test]
    fn a_selected_card_is_forgotten_only_when_the_pointer_leaves_it() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(150),
            ))
            .init_resource::<State>()
            .add_systems(Update, hover);
        let card = app.world_mut().spawn((Card(4), Hovered(false))).id();
        let sheet = app
            .world_mut()
            .spawn((part(4, Kind::Sheet), Node::default(), Visibility::Inherited))
            .id();
        let top = |app: &App| app.world().get::<Node>(sheet).map(|node| node.top);
        app.world_mut().resource_mut::<State>().preview = Some(4);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<State>().preview, Some(4));
        assert_eq!(top(&app), Some(px(359.)), "the sheet waits below the card");
        app.world_mut().entity_mut(card).insert(Hovered(true));
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(app.world().resource::<State>().preview, Some(4));
        assert_eq!(top(&app), Some(px(132.)), "the sheet is up after 300 ms");
        app.world_mut().entity_mut(card).insert(Hovered(false));
        app.update();
        assert_eq!(app.world().resource::<State>().preview, None);
        assert_eq!(top(&app), Some(px(359.)));
    }
}
