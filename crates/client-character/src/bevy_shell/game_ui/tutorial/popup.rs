//! The tutorial's full-picture windows: their pictures, sizes and places.
use super::super::{GameModal, GameRegions};
use crate::bevy_shell::{
    game_ui::{
        dialog::{OtuiDialog, dialog_frame},
        parts::{self, LocalPicture},
    },
    local_art::{
        Art,
        skin::{ButtonColor, Dress},
    },
    ui::{Skins, sheet, window_layout::WindowLayer},
};
use bevy::{prelude::*, window::PrimaryWindow};
use oteryn_client_ui::{lfmt, tr};
use oteryn_client_ui_bevy as source;

/// The hint that leads to the choice of a vocation.
pub const WELCOME: u8 = 2;
/// The levels whose picture opens once, when the character reaches them.
pub const LEVELS: [u8; 2] = [10, 20];

const START_BUTTON: Art = Art::new("images/tutorial/button_startplaying_idle.png", 120, 33);
const CREST: LocalPicture = LocalPicture::whole("images/tutorial/backdrop_crest.png", 145, 56);
/// How far the crest rises above its window.
const CREST_RISE: f32 = 33.;
/// The frame and the margin around the content of a window.
const BORDER: f32 = 16.;

/// The picture that an open tutorial window shows.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct TutorialPicture(pub Art);

/// A window in the middle of the game map, never outside the screen.
#[derive(Component)]
pub(super) struct Placed {
    /// The size before the first layout.
    pub size: Vec2,
    pub crest: bool,
}

pub(super) enum Title {
    None,
    Caption,
    /// A picture under the crest, and the words in its place.
    Banner(Art, String),
}
pub(super) struct Popup {
    pub title: Title,
    pub picture: Art,
    /// The left and bottom edge of the green button on the picture, which then has no Ok.
    pub button: Option<[f32; 2]>,
}

impl Popup {
    pub fn of_hint(id: u8) -> Option<Self> {
        let (file, width, height) = match id {
            1 => ("images/tutorial/hint_01_alternativecontrols.png", 400, 340),
            WELCOME => {
                return Some(Self {
                    title: Title::None,
                    picture: Art::new(
                        "images/tutorial/backdrop_popup_welcometotibia.png",
                        926,
                        359,
                    ),
                    button: Some([129., 45.]),
                });
            }
            3 => ("images/tutorial/hint_03_vocationknight.png", 400, 400),
            4 => ("images/tutorial/hint_04_vocationpaladin.png", 400, 400),
            5 => ("images/tutorial/hint_05_vocationsorcerer.png", 400, 400),
            6 => ("images/tutorial/hint_06_vocationdruid.png", 400, 400),
            7 => ("images/tutorial/hint_07_arrivalmain.png", 550, 400),
            11 => ("images/tutorial/hint_11_vocationmonk.png", 400, 400),
            13 => {
                return Some(Self {
                    title: Title::Banner(
                        Art::new(
                            "images/tutorial/banner_tutorialpopup_welcometotibia.png",
                            320,
                            44,
                        ),
                        tr!("Welcome").to_owned(),
                    ),
                    picture: Art::new(
                        "images/tutorial/backdrop_popup_welcometonewhaven.png",
                        454,
                        419,
                    ),
                    button: Some([163., 33.]),
                });
            }
            14 => {
                return Some(Self {
                    title: Title::Banner(
                        Art::new(
                            "images/tutorial/banner_tutorialpopup_theworldawaits.png",
                            250,
                            44,
                        ),
                        tr!("The World Awaits").to_owned(),
                    ),
                    picture: Art::new(
                        "images/tutorial/backdrop_popup_theworldawaits.png",
                        852,
                        333,
                    ),
                    button: None,
                });
            }
            _ => return None,
        };
        Some(Self {
            title: Title::Caption,
            picture: Art::new(file, width, height),
            button: None,
        })
    }

    pub fn of_level(level: u8) -> Option<Self> {
        let (banner, width, picture) = match level {
            10 => (
                "images/tutorial/banner_tutorialpopup_level10.png",
                316,
                "images/tutorial/backdrop_popup_level10.png",
            ),
            20 => (
                "images/tutorial/banner_tutorialpopup_level20.png",
                262,
                "images/tutorial/backdrop_popup_level20.png",
            ),
            _ => return None,
        };
        Some(Self {
            title: Title::Banner(Art::new(banner, width, 44), lfmt!("Level {}", level)),
            picture: Art::new(picture, 852, 390),
            button: None,
        })
    }

    fn size(&self) -> Vec2 {
        let picture = UVec2::new(self.picture.width, self.picture.height).as_vec2() + 2.;
        let above = match self.title {
            Title::None => BORDER,
            Title::Caption => BORDER + 13.,
            Title::Banner(..) => BORDER + 64.,
        };
        let below = BORDER + if self.button.is_some() { 0. } else { 42. };
        picture + Vec2::new(2. * BORDER, above + below)
    }

    /// Spawns the window and returns it with the button that closes it. `text` stands in the
    /// place of the picture while the player has none.
    pub fn spawn(&self, commands: &mut Commands, skins: &Skins, text: &str) -> [Entity; 2] {
        let crest = matches!(self.title, Title::Banner(..));
        let mut window = commands.spawn((
            GameModal,
            TutorialPicture(self.picture),
            Placed {
                size: self.size(),
                crest,
            },
        ));
        if let Title::None = self.title {
            // The first window of a new character waits for its button.
            window.try_insert(GlobalZIndex(150));
        } else {
            // The player may have to fight on beside a hint.
            window.try_insert((WindowLayer("tutorial"), GlobalZIndex(110)));
        }
        if let Title::Caption = self.title {
            window.try_insert((
                dialog_frame(skins.frame.clone()),
                sheet::named("tutorial.popup.captioned"),
            ));
        } else {
            window.try_insert((
                OtuiDialog,
                source::frame(skins.frame.clone(), [4.; 4]),
                sheet::named("tutorial.popup"),
            ));
        }
        let window = window.id();
        match &self.title {
            Title::None => {}
            Title::Caption => {
                source::dialog_caption(commands, window, tr!("Tutorial"), skins.font.clone());
            }
            Title::Banner(art, words) => {
                let banner = commands
                    .spawn((sheet::named("tutorial.popup.banner"), ChildOf(window)))
                    .id();
                let words = words_of(commands, skins, banner, words);
                over(commands, banner, *art, words);
            }
        }
        let [width, height] = [self.picture.width, self.picture.height].map(|side| side as f32);
        let [width, height] = [px(width + 2.), px(height + 2.)];
        let room = commands
            .spawn((
                sheet::styled(
                    "tutorial.popup.picture",
                    Node {
                        width,
                        height,
                        ..default()
                    },
                ),
                source::frame(skins.inset.clone(), [1.; 4]),
                ChildOf(window),
            ))
            .id();
        let words = words_of(commands, skins, room, text);
        over(commands, room, self.picture, words);
        let button = if let Some([left, bottom]) = self.button {
            // The decoration is 6 pixels wider than the button, and 7 below it.
            start_button(
                commands,
                skins,
                room,
                tr!("Journey On"),
                [left - 6., bottom - 7.],
            )
        } else {
            commands.spawn((
                sheet::named("tutorial.popup.separator"),
                sheet::background("tutorial.popup.separator"),
                sheet::border_color("tutorial.popup.separator"),
                Dress::Groove,
                ChildOf(window),
            ));
            let footer = commands
                .spawn((sheet::named("tutorial.popup.footer"), ChildOf(window)))
                .id();
            let button = commands
                .spawn((source::button(skins.buttons.clone(), 43.), ChildOf(footer)))
                .id();
            commands.spawn((
                source::button_caption(tr!("Ok"), skins.font.clone()),
                ChildOf(button),
            ));
            button
        };
        if crest {
            let place = commands
                .spawn((
                    sheet::named("tutorial.crest"),
                    Pickable::IGNORE,
                    ChildOf(window),
                ))
                .id();
            parts::exact(commands, skins, place, CREST);
        }
        [window, button]
    }
}

/// Centred words that wrap in the room of a picture.
fn words_of(commands: &mut Commands, skins: &Skins, parent: Entity, words: &str) -> Entity {
    commands
        .spawn((
            source::text(words, source::font(skins.font.clone(), false)),
            sheet::named("tutorial.words"),
            ChildOf(parent),
        ))
        .try_insert(TextLayout::justify(Justify::Center))
        .id()
}

/// The player's picture in its own size in the place of `built_in`.
pub(super) fn over(commands: &mut Commands, parent: Entity, art: Art, built_in: Entity) -> Entity {
    let [width, height] = [art.width, art.height].map(|side| side as f32);
    let picture = LocalPicture { art, cell: None };
    let room = parts::over(commands, parent, picture, built_in, width.max(height));
    let [width, height] = [px(width), px(height)];
    commands
        .entity(room)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.width = width;
            node.height = height;
        });
    room
}

/// The green button in its golden decoration, whose left and bottom edge are given.
pub(super) fn start_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    caption: &str,
    [left, bottom]: [f32; 2],
) -> Entity {
    let decoration = commands
        .spawn((
            sheet::styled(
                "tutorial.start",
                Node {
                    left: px(left),
                    bottom: px(bottom),
                    ..default()
                },
            ),
            Dress::Back(START_BUTTON),
            ZIndex(1),
            ChildOf(parent),
        ))
        .id();
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 108.),
            ButtonColor::Green,
            ChildOf(decoration),
        ))
        .id();
    commands.spawn((
        source::button_caption(caption, skins.font.clone()),
        ChildOf(button),
    ));
    button
}

pub(super) fn place(
    regions: Option<Res<GameRegions>>,
    scale: Option<Res<UiScale>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    areas: Query<(&ComputedNode, &UiGlobalTransform), Without<Placed>>,
    mut placed: Query<(&Placed, &ComputedNode, &mut Node)>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let screen = window.size() / scale.map_or(1., |scale| scale.0);
    let center = regions
        .and_then(|regions| areas.get(regions.world).ok())
        .filter(|(node, _)| node.size().cmpgt(Vec2::ZERO).all())
        .map_or(screen / 2., |(node, at)| {
            at.translation * node.inverse_scale_factor()
        });
    for (placed, computed, mut node) in &mut placed {
        let size = if computed.size().cmpgt(Vec2::ZERO).all() {
            computed.size() * computed.inverse_scale_factor()
        } else {
            placed.size
        };
        let least = Vec2::new(0., if placed.crest { CREST_RISE } else { 0. });
        let most = (screen - size).max(least);
        let at = (center - size / 2.).clamp(least, most).round();
        // The layout rounds the size by the place, so a step of one pixel would go back and forth.
        let near = |side: Val, at: f32| matches!(side, Val::Px(now) if (now - at).abs() < 1.5);
        if !near(node.left, at.x) || !near(node.top, at.y) {
            node.left = px(at.x);
            node.top = px(at.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hint_with_a_picture_has_its_own() {
        let mut files: Vec<_> = (0..=u8::MAX)
            .filter_map(|id| Popup::of_hint(id).or_else(|| Popup::of_level(id)))
            .map(|popup| popup.picture.file)
            .collect();
        assert_eq!(files.len(), 12);
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), 12);
        for level in LEVELS {
            assert!(Popup::of_level(level).is_some());
        }
    }
}
