//! The small view of OTClient's `unjustifiedpoints.otui`: the open PvP situations, the skull and
//! its days on the left, the bars of the day, the week and the month on the right.
use super::super::hud::Glyphs;
use super::*;
use crate::bevy_shell::local_art::{Art, skin::Dress};
use crate::bevy_shell::ui::sheet;
use bevy::{picking::hover::Hovered, window::PrimaryWindow};
use std::time::Duration;

const SOCKET: f32 = 15.;
const TRACK: Art = Art::new(
    "images/skin/classic/unjustified-points-bar-background.png",
    71,
    5,
);
const DENT: Art = Art::new(
    "images/skin/classic/unjustified-points-skull-dent.png",
    15,
    15,
);

#[derive(Component)]
pub struct Summary;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Open,
    Days,
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Skull {
    Current,
    /// The skull that the kills of a period lead to.
    Next,
}
/// The filled part of the bar of a period.
#[derive(Component)]
pub struct Fill(pub usize);
/// What an element says under the pointer.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Tip {
    Open,
    Skull,
    Days,
    Period(usize),
}
#[derive(Component)]
pub struct Tooltip;

pub(super) fn spawn(commands: &mut Commands, skins: &Skins) -> Entity {
    let summary = commands
        .spawn((
            Summary,
            sheet::styled(
                "unjustified.summary",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    let left = commands
        .spawn(sheet::styled(
            "unjustified.summary.left",
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let open = line(commands, skins, Line::Open, Tip::Open);
    let current = socket(commands, Skull::Current);
    commands
        .entity(current)
        .try_insert((Tip::Skull, Hovered::default()));
    let days = line(commands, skins, Line::Days, Tip::Days);
    commands.entity(left).add_children(&[open, current, days]);
    let right = commands
        .spawn(sheet::styled(
            "unjustified.summary.right",
            Node {
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    for period in 0..3 {
        let row = commands
            .spawn((
                Tip::Period(period),
                Hovered::default(),
                sheet::styled(
                    "unjustified.period",
                    Node {
                        width: percent(100.),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
            ))
            .id();
        let track = commands
            .spawn((
                sheet::styled(
                    "unjustified.period.track",
                    Node {
                        flex_grow: 1.,
                        ..default()
                    },
                ),
                sheet::background("unjustified.period.track"),
                Dress::Back(TRACK),
            ))
            .id();
        let fill = commands
            .spawn((
                Fill(period),
                sheet::styled(
                    "unjustified.period.fill",
                    Node {
                        width: percent(0.),
                        height: percent(100.),
                        ..default()
                    },
                ),
                BackgroundColor(Color::NONE),
                Dress::Points,
            ))
            .id();
        commands.entity(track).add_child(fill);
        let next = socket(commands, Skull::Next);
        commands.entity(row).add_children(&[track, next]);
        commands.entity(right).add_child(row);
    }
    commands.entity(summary).add_children(&[left, right]);
    summary
}

fn line(commands: &mut Commands, skins: &Skins, line: Line, tip: Tip) -> Entity {
    commands
        .spawn((
            line,
            tip,
            Hovered::default(),
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .try_insert(Pickable::default())
        .id()
}

/// The dark square that holds a skull.
fn socket(commands: &mut Commands, skull: Skull) -> Entity {
    let socket = commands
        .spawn((
            sheet::styled(
                "unjustified.socket",
                Node {
                    width: px(SOCKET),
                    height: px(SOCKET),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            sheet::background("unjustified.socket"),
            Dress::Back(DENT),
        ))
        .id();
    let picture = commands
        .spawn((
            skull,
            ImageNode::default(),
            sheet::styled(
                "unjustified.socket.skull",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(socket).add_child(picture);
    socket
}

/// What the window says about the last answer of the server.
struct View {
    open: usize,
    skull: u8,
    days: u64,
    /// Points and limit of each period, once the server has told them.
    periods: Option<[(u64, u64); 3]>,
}

fn view(panel: &Panel) -> View {
    let elapsed = panel.status_received_at.map_or(0, |at| {
        u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
    });
    let timer = panel.skull_timer.filter(|timer| timer.skull != 0);
    let skull = timer.map_or(0, |timer| timer.skull);
    View {
        open: panel
            .unjustified
            .as_ref()
            .and_then(|snapshot| snapshot.open_situations.as_ref())
            .map_or(0, Vec::len),
        skull,
        days: timer
            .and_then(|timer| timer.remaining_seconds(elapsed))
            .map_or(0, |seconds| seconds.div_ceil(24 * 60 * 60)),
        periods: panel.unjustified.as_ref().map(|snapshot| {
            // A red or black skull counts towards the black one.
            let black = panel.black_limits_milli.filter(|_| marked(skull));
            std::array::from_fn(|index| {
                let window = snapshot.windows[index];
                let limit = black.map_or(window.limit_milli, |limits| limits[index]);
                (window.points_milli, limit)
            })
        }),
    }
}

/// A red or a black skull.
fn marked(skull: u8) -> bool {
    matches!(skull, 4 | 5)
}

impl View {
    fn line(&self, line: Line) -> String {
        match (line, pl()) {
            (Line::Open, false) => format!("Open: {}", self.open),
            (Line::Open, true) => format!("Otwarte: {}", self.open),
            (Line::Days, false) => format!("{} days", self.days),
            (Line::Days, true) => format!("{} dni", self.days),
        }
    }

    fn picture(&self, skull: Skull) -> u8 {
        match skull {
            Skull::Current if marked(self.skull) => self.skull,
            Skull::Current => 0,
            Skull::Next if marked(self.skull) => 5,
            Skull::Next => 4,
        }
    }

    fn tip(&self, tip: Tip) -> String {
        let text = match tip {
            Tip::Open => ["Open PvP Situations", "Otwarte sytuacje PvP"],
            Tip::Skull if !marked(self.skull) => ["You have no skull", "Nie masz czaszki"],
            Tip::Days if self.days == 0 => ["No Skull time active", "Brak czasu czaszki"],
            Tip::Skull | Tip::Days => ["Remaining skull time", "Pozostały czas czaszki"],
            Tip::Period(period) => return self.period(period),
        };
        text[usize::from(pl())].into()
    }

    fn period(&self, period: usize) -> String {
        let length = if pl() {
            ["24 godzin", "7 dni", "30 dni"]
        } else {
            ["24 hours", "7 days", "30 days"]
        };
        let mut text = if pl() {
            format!("Punkty z ostatnich {}.", length[period])
        } else {
            format!(
                "Unjustified points gained during the last {}.",
                length[period]
            )
        };
        if let Some((points, limit)) = self.periods.map(|periods| periods[period]) {
            let left = limit.saturating_sub(points).div_ceil(1000);
            let left = match (left, pl()) {
                (left, true) => format!("\nPozostało zabójstw: {left}."),
                (1, false) => "\n1 kill left.".into(),
                (left, false) => format!("\n{left} kills left."),
            };
            text.push_str(&left);
        }
        text
    }
}

pub(super) fn draw(
    owner: NonSend<HostOwner>,
    mut lines: Query<(&Line, &mut Text)>,
    mut fills: Query<(&Fill, &mut Node, &mut BackgroundColor), Without<Skull>>,
    mut skulls: Query<(&Skull, &mut Node, &mut ImageNode)>,
    mut glyphs: Local<Glyphs>,
    mut images: ResMut<Assets<Image>>,
    own: Option<Res<super::super::art::LocalIcons>>,
) {
    if lines.is_empty() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let view = view(&play.link.party_skull_panel());
    for (line, mut text) in &mut lines {
        let value = view.line(*line);
        if text.0 != value {
            text.0 = value;
        }
    }
    for (fill, mut node, mut color) in &mut fills {
        let ratio = view.periods.map_or(0., |periods| {
            let (points, limit) = periods[fill.0];
            if limit == 0 {
                0.
            } else {
                points.min(limit) as f64 / limit as f64
            }
        });
        let width = percent((ratio * 100.) as f32);
        if node.width != width {
            node.width = width;
        }
        color.set_if_neq(BackgroundColor(period_color(fill.0, ratio)));
    }
    let (graphics, _) = play.view.scene().hud_graphics();
    for (skull, mut node, mut image) in &mut skulls {
        let handle = glyphs.skull(
            graphics.clone(),
            view.picture(*skull),
            &mut images,
            own.as_deref(),
        );
        let display = if handle.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        if let Some(handle) = handle
            && image.image != handle
        {
            image.image = handle;
        }
    }
}

/// The element under the pointer since when, and the tooltip that is on the screen.
#[derive(Default)]
pub(super) struct Dwell {
    over: Option<(Entity, Duration)>,
    label: Option<Entity>,
}

#[allow(clippy::too_many_arguments)] // The pointer, the settings and the skin of one tooltip.
pub(super) fn hint(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    tips: Query<(Entity, &Tip, &Hovered)>,
    mut texts: Query<&mut Text, With<Tooltip>>,
    mut dwell: Local<Dwell>,
) {
    let prefs = &owner.settings.preferences;
    let target = tips
        .iter()
        .find(|(.., hovered)| hovered.get())
        .filter(|_| prefs.tooltips_enabled && !owner.input_locked());
    let over = target.map(|(entity, ..)| entity);
    if dwell.over.map(|(entity, _)| entity) != over {
        dwell.over = over.map(|entity| (entity, time.elapsed()));
        if let Some(label) = dwell.label.take() {
            commands.entity(label).try_despawn();
        }
    }
    let (Some((_, tip, _)), Some((_, since)), Some(play)) = (target, dwell.over, &owner.play)
    else {
        return;
    };
    if time.elapsed().saturating_sub(since) < Duration::from_millis(prefs.tooltip_delay_ms.into()) {
        return;
    }
    let value = view(&play.link.party_skull_panel()).tip(*tip);
    if let Some(label) = dwell.label {
        if let Ok(mut text) = texts.get_mut(label)
            && text.0 != value
        {
            text.0 = value;
        }
        return;
    }
    let Some((window, cursor)) = windows
        .single()
        .ok()
        .and_then(|window| Some((window, window.cursor_position()?)))
    else {
        return;
    };
    let factor = scale.map_or(1., |scale| scale.0.max(0.01));
    let size = Vec2::new(window.width(), window.height()) / factor;
    let pointer = cursor / factor;
    let (name, mut node, mark) = sheet::styled(
        "Unjustified points tooltip",
        Node {
            position_type: PositionType::Absolute,
            ..default()
        },
    );
    if pointer.x > size.x * 0.5 {
        node.right = px(size.x - pointer.x + 10.);
    } else {
        node.left = px(pointer.x + 10.);
    }
    if pointer.y > size.y * 0.5 {
        node.bottom = px(size.y - pointer.y + 8.);
    } else {
        node.top = px(pointer.y + 14.);
    }
    dwell.label = Some(
        commands
            .spawn((
                Tooltip,
                (name, node, mark),
                source::text(&value, source::font(skins.font.clone(), false)),
                sheet::background("Unjustified points tooltip"),
                GlobalZIndex(160),
            ))
            .id(),
    );
}
