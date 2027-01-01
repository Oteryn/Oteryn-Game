//! The slider and the list of an option page.
use super::*;
use crate::bevy_shell::local_art::{controls::STEPS, skin::Dress};
use crate::bevy_shell::ui::sheet;
use bevy::ui::{MaxTrackSizingFunction, MinTrackSizingFunction};
use bevy::ui_widgets::{Slider, SliderRange, SliderStep, SliderThumb, SliderValue};

/// A slider is 175 pixels long with its steps of 12 pixels at both ends.
const TRAVEL: f32 = 151.;
const STEP: f32 = 12.;

/// The least height of a row, the column of its caption, the width of a list and the longest way
/// of a slider.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub height: f32,
    pub caption: Val,
    pub choice: f32,
    pub travel: f32,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            height: 20.,
            caption: Val::Auto,
            choice: 150.,
            travel: TRAVEL,
        }
    }
}

fn cell(column: i16, node: Node) -> Node {
    Node {
        grid_column: GridPlacement::start(column),
        grid_row: GridPlacement::start(1),
        ..node
    }
}

fn row(
    commands: &mut Commands,
    skins: &Skins,
    label: &str,
    look: Look,
    caption: TextLayout,
    columns: Vec<RepeatedGridTrack>,
) -> Entity {
    let entity = commands
        .spawn(sheet::styled(
            "options.row",
            Node {
                display: Display::Grid,
                min_height: px(look.height),
                grid_template_columns: columns,
                ..default()
            },
        ))
        .id();
    let text = commands
        .spawn(source::text(
            format!("{label}:"),
            source::font(skins.font.clone(), false),
        ))
        .try_insert((
            caption,
            Name::new("options.row.caption"),
            cell(
                1,
                sheet::layout(
                    "options.row.caption",
                    Node {
                        width: look.caption,
                        ..default()
                    },
                ),
            ),
        ))
        .id();
    commands.entity(entity).add_child(text);
    entity
}

/// The caption without its unit, and the unit, which follows the number.
pub(super) fn unit(label: &str) -> (&str, &'static str) {
    for (end, unit) in [(" (%)", "%"), (" (ms)", "ms"), (" (px)", "px")] {
        if let Some(label) = label.strip_suffix(end) {
            return (label, unit);
        }
    }
    (label, "")
}

/// A caption without a column of its own stays in one line. It would else get as narrow as its
/// longest word, or as high as one word in each line.
fn caption(look: Look) -> (TextLayout, RepeatedGridTrack) {
    if look.caption == Val::Auto {
        (TextLayout::no_wrap(), GridTrack::max_content())
    } else {
        (TextLayout::default(), GridTrack::auto())
    }
}

pub(super) fn number(
    commands: &mut Commands,
    skins: &Skins,
    field: Row,
    [min, max]: [u16; 2],
    value: u16,
    look: Look,
) -> Entity {
    let (label, unit) = unit(localized(field.label));
    let (caption, column) = caption(look);
    let row = row(
        commands,
        skins,
        label,
        look,
        caption,
        vec![
            column,
            GridTrack::auto(),
            GridTrack::auto(),
            GridTrack::flex(1.),
            GridTrack::px(STEP),
            GridTrack::minmax(
                MinTrackSizingFunction::Px(46.),
                MaxTrackSizingFunction::Px(look.travel),
            ),
            GridTrack::px(STEP),
        ],
    );
    let slider = commands
        .spawn((
            Slider::default(),
            SliderRange::new(f32::from(min), f32::from(max)),
            SliderStep(f32::from(field.step())),
            SliderValue(f32::from(value)),
            Control::Number(field.id),
            Name::new(field.id),
            TabIndex(0),
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled_as(
                "options.row.slider",
                cell(
                    6,
                    Node {
                        height: px(STEP),
                        ..default()
                    },
                ),
            ),
        ))
        .observe(slide)
        .id();
    let travel = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "options.row.travel",
                Node {
                    right: px(STEP),
                    ..default()
                },
            ),
        ))
        .id();
    let thumb = commands
        .spawn((
            SliderThumb,
            Thumb(slider),
            source::frame(skins.buttons.up.clone(), [1.; 4]),
            sheet::styled(
                "options.row.thumb",
                Node {
                    left: percent(
                        SliderRange::new(f32::from(min), f32::from(max))
                            .thumb_position(f32::from(value))
                            .clamp(0., 1.)
                            * 100.,
                    ),
                    width: px(STEP),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(travel).add_child(thumb);
    commands.entity(slider).add_child(travel);
    for (up, column) in [(false, 5), (true, 7)] {
        let step = button(
            commands,
            skins,
            if up { ">" } else { "<" },
            STEP,
            Control::Step(field.id, up),
            &format!("{}.{}", field.id, if up { "more" } else { "less" }),
        );
        commands.entity(step).try_insert((
            STEPS[usize::from(up)],
            // The arrow keys move the slider itself.
            TabIndex(-1),
            sheet::Rule("options.row.step"),
            cell(
                column,
                sheet::layout(
                    "options.row.step",
                    Node {
                        width: px(STEP),
                        height: px(STEP),
                        ..default()
                    },
                ),
            ),
        ));
        commands.entity(row).add_child(step);
    }
    if !unit.is_empty() {
        commands.spawn((
            source::text(unit, source::font(skins.font.clone(), false)),
            Name::new("options.row.unit"),
            cell(3, sheet::layout("options.row.unit", Node::default())),
            ChildOf(row),
        ));
    }
    let label = commands
        .spawn((
            NumberCaption(field.id),
            source::text(value.to_string(), source::font(skins.font.clone(), false)),
            cell(2, Node::default()),
        ))
        .id();
    commands.entity(row).add_children(&[slider, label]);
    row
}

pub(super) fn choice(
    commands: &mut Commands,
    skins: &Skins,
    field: Row,
    values: &[&'static str],
    value: usize,
    look: Look,
) -> Entity {
    // The longest entry stays clear of the arrow at the right end.
    let width = values
        .iter()
        .map(|value| 30. + 7. * localized(value).chars().count() as f32)
        .fold(look.choice, f32::max);
    let row = row(
        commands,
        skins,
        localized(field.label),
        look,
        caption(look).0,
        vec![
            GridTrack::max_content(),
            GridTrack::auto(),
            GridTrack::flex(1.),
        ],
    );
    let editor = button(
        commands,
        skins,
        "",
        width,
        Control::Choice(field.id),
        field.id,
    );
    commands
        .entity(editor)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.grid_column = GridPlacement::start(2);
            node.grid_row = GridPlacement::start(1);
        });
    crate::bevy_shell::game_ui::parts::arrow(commands, editor, false);
    let caption = commands
        .spawn((
            ChoiceCaption(field.id),
            source::button_caption(
                localized(values.get(value).copied().unwrap_or("")),
                skins.font.clone(),
            ),
        ))
        .id();
    commands
        .entity(editor)
        .add_child(caption)
        .try_insert(Dress::DropDown);
    let popup = commands
        .spawn((
            ChoicePopup(field.id),
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::background("options.row.choices"),
            sheet::styled(
                "options.row.choices",
                Node {
                    // Keep the choices inside the scrollable layout. Absolute popups
                    // were painted behind the next framed row in the classic theme.
                    grid_column: GridPlacement::start(2),
                    grid_row: GridPlacement::start(2),
                    display: Display::None,
                    ..default()
                },
            ),
            ZIndex(20),
        ))
        .id();
    for (index, label) in values.iter().enumerate() {
        let entity = button(
            commands,
            skins,
            localized(label),
            width,
            Control::Select(field.id, index),
            &format!("{}.{}", field.id, index),
        );
        if index == value {
            commands.entity(entity).try_insert(bevy::ui::Checked);
        }
        commands.entity(popup).add_child(entity);
    }
    commands.entity(row).add_children(&[editor, popup]);
    row
}
