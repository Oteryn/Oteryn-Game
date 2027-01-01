//! The blessings that the character got and lost, newest first, in the place of the other parts.
use super::{super::*, label, section};
use crate::bevy_shell::game_ui::parts::scrollbar;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    ui::ScrollPosition,
    ui_widgets::{Activate, ScrollArea},
};
use oteryn_client_runtime::cyclopedia_character::blessings_dialog::HistoryEntry;

/// The height of the table with its head.
const HEIGHT: f32 = 300.;

/// The player looks at the history instead of the blessings.
#[derive(Default, Resource)]
pub struct Open(pub bool);
/// The parts of the window that change places.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The blessings and the rules of a death.
    Front,
    /// As `Front`, once the server has told the promotion.
    Promotion,
    History,
}
/// The rows of the table.
#[derive(Component)]
pub struct Rows;
/// The button between the two views.
#[derive(Component)]
pub struct ToggleHistory;
/// What the rows were made of: the events, or the reason why there are none.
type Shown = Result<Vec<HistoryEntry>, &'static str>;

pub(super) fn spawn(commands: &mut Commands, skins: &Skins, window: Entity) {
    let part = section(commands, skins, window, oteryn_client_ui::tr!("History"));
    commands
        .entity(part)
        .try_insert((Name::new("blessings.history"), Page::History))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = Display::None;
            node.height = px(HEIGHT);
        });
    row(
        commands,
        skins,
        part,
        [
            oteryn_client_ui::tr!("Date"),
            oteryn_client_ui::tr!("Event"),
        ],
        Color::srgb_u8(54, 54, 54),
    );
    let body = commands
        .spawn((
            sheet::styled(
                "blessings.history.body",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(part),
        ))
        .id();
    let rows = commands
        .spawn((
            Rows,
            ScrollArea,
            ScrollPosition::default(),
            Pickable::default(),
            sheet::styled(
                "blessings.history.rows",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            ChildOf(body),
        ))
        .id();
    scrollbar(commands, body, rows);
}

/// The button in the foot of the window; its caption follows the view.
pub(super) fn button(commands: &mut Commands, skins: &Skins, parent: Entity) {
    commands
        .spawn((
            bevy::ui_widgets::Button,
            TabIndex(0),
            ToggleHistory,
            source::text(
                oteryn_client_ui::tr!("History"),
                source::font(skins.font.clone(), false),
            ),
            sheet::styled(
                "blessings.history.toggle",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .try_insert(Pickable::default())
        .observe(toggle);
}

fn toggle(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut open: ResMut<Open>,
) {
    if !owner.input_locked() && guard.allows(event.entity) {
        open.0 = !open.0;
    }
}

/// Shows the chosen view; a window opened again starts with the blessings.
pub(super) fn turn(
    owner: NonSend<HostOwner>,
    widget: Option<Res<EquipmentWidget>>,
    mut open: ResMut<Open>,
    mut pages: Query<(&Page, &mut Node)>,
    mut captions: Query<&mut Text, With<ToggleHistory>>,
) {
    if !widget.is_some_and(|widget| widget.blessings) {
        if !open.0 {
            return;
        }
        open.0 = false;
    }
    let promotion = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.blessings_panel().current_details().is_some());
    for (page, mut node) in &mut pages {
        let shown = match page {
            Page::Front => !open.0,
            Page::Promotion => !open.0 && promotion,
            Page::History => open.0,
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    let caption = if open.0 {
        oteryn_client_ui::tr!("Back")
    } else {
        oteryn_client_ui::tr!("History")
    };
    for mut text in &mut captions {
        if text.0 != caption {
            caption.clone_into(&mut text.0);
        }
    }
}

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    open: Res<Open>,
    lists: Query<Entity, With<Rows>>,
    mut shown: Local<Option<Shown>>,
) {
    let Some(play) = owner.play.as_ref().filter(|_| open.0) else {
        return;
    };
    let panel = play.link.blessings_panel();
    let next: Shown = match panel.current_details() {
        Some(details) if details.history.is_empty() => Err(oteryn_client_ui::tr!(
            "No blessing has been received or lost yet."
        )),
        Some(details) => Ok(details.history.clone()),
        None => Err(panel.feedback.map_or_else(
            || oteryn_client_ui::tr!("The server has not sent the history of the blessings."),
            oteryn_client_ui::localization::tr,
        )),
    };
    if shown.as_ref() == Some(&next) {
        return;
    }
    for list in &lists {
        commands.entity(list).despawn_children();
        match &next {
            Ok(events) => {
                for (index, event) in events.iter().enumerate() {
                    let shade = if index % 2 == 0 {
                        Color::srgba_u8(0, 0, 0, 18)
                    } else {
                        Color::srgba_u8(255, 255, 255, 18)
                    };
                    let texts = [local_time(event.at_unix_ms), happened(event)];
                    row(
                        &mut commands,
                        &skins,
                        list,
                        texts.each_ref().map(String::as_str),
                        shade,
                    );
                }
            }
            Err(reason) => row(&mut commands, &skins, list, ["", *reason], Color::NONE),
        }
    }
    *shown = Some(next);
}

/// A row of the table: the date and what happened.
fn row(commands: &mut Commands, skins: &Skins, parent: Entity, texts: [&str; 2], shade: Color) {
    let row = commands
        .spawn((
            sheet::styled(
                "blessings.history.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BackgroundColor(shade),
            ChildOf(parent),
        ))
        .id();
    for (index, text) in texts.into_iter().enumerate() {
        let node = if index == 0 {
            sheet::styled(
                "blessings.history.date",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            )
        } else {
            sheet::styled(
                "blessings.history.event",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            )
        };
        commands
            .spawn((
                source::text(text, source::font(skins.font.clone(), false)),
                node,
                ChildOf(row),
            ))
            .try_insert(TextLayout::default());
    }
}

fn happened(event: &HistoryEntry) -> String {
    let names = event
        .blessings
        .iter()
        .map(|key| label(key))
        .collect::<Vec<_>>()
        .join(", ");
    if event.acquired {
        oteryn_client_ui::lfmt!("Received: {}", names)
    } else {
        oteryn_client_ui::lfmt!("Lost on death: {}", names)
    }
}

/// The moment as the clock of the player's computer shows it.
pub fn local_time(unix_ms: u64) -> String {
    i64::try_from(unix_ms)
        .ok()
        .and_then(|time| jiff::Timestamp::from_millisecond(time).ok())
        .map_or_else(String::new, |time| {
            time.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d, %H:%M:%S")
                .to_string()
        })
}
