//! The tab with the round picture: the chosen slice, information and presets at the left, the
//! perks the build gives at the right.
mod facts;
use super::{
    parts::{Cells, HoverText, ListSpec, LocalPicture, list, progress},
    shell::{DIM, boxed, button, group, label, scrolling},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    picking::{
        events::{PointerClick, PointerPress},
        pointer::PointerButton,
    },
    ui::{Checked, InteractionDisabled},
};
pub use facts::presets_of;
use facts::{Book, Chosen, Gains, Information, Steps, chosen, gains, information, stage, steps};
use oteryn_client_ui_bevy as source;

/// The lines of an active and of an inactive perk.
pub(super) const ACTIVE: Color = source::TEXT_COLOR;
/// The heights of the boxes at the right, with 5 pixels between them.
const DEDICATION: f32 = 95.;
const CONVICTION: f32 = 150.;
const VESSELS: f32 = 150.;
const REVELATION: f32 = 112.;
const DOMAIN_CORNERS: [(bool, bool); 4] =
    [(true, true), (false, true), (false, false), (true, false)];

#[derive(PartialEq)]
struct Holders {
    summary: bool,
    vessels: Vec<(Option<u8>, bool, bool, String)>,
    /// The quality of the gem in each vessel.
    gems: Vec<Option<u8>>,
}

/// Whether the corners have pictures, and the stage, choice and name of each.
type Corners = (bool, Vec<(usize, bool, String)>);

pub struct View {
    round: Entity,
    look: Option<(round::Look, Vec<round::art::Corner>)>,
    icons: Region<Vec<[Option<LocalPicture>; 2]>>,
    corners: Region<Corners>,
    chosen: Region<Chosen>,
    steps: Region<Steps>,
    information: Region<Information>,
    book: Region<Book>,
    gains: Region<Gains>,
    vessels: Region<Holders>,
}

pub fn build(commands: &mut Commands, skins: &Skins, page: Entity) -> View {
    let column = |commands: &mut Commands, width: f32| {
        group(
            commands,
            page,
            sheet::styled(
                "wheel.column",
                Node {
                    width: px(width),
                    height: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        )
    };
    let left = column(commands, 213.);
    let selection = boxed(
        commands,
        skins,
        left,
        tr!("Selection"),
        Vec2::new(213., 250.),
    );
    let chosen = group(
        commands,
        selection,
        sheet::styled(
            "wheel.selection",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let steps = group(
        commands,
        selection,
        sheet::styled(
            "wheel.selection.steps",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let below = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "wheel.lower",
                Node {
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(left),
        ))
        .id();
    // Only one of the two is ever filled; an empty one takes no room.
    let part = |commands: &mut Commands| {
        group(
            commands,
            below,
            sheet::styled(
                "wheel.lower.part",
                Node {
                    width: percent(100.),
                    max_height: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        )
    };
    let information = part(commands);
    let book = part(commands);
    let middle = group(
        commands,
        page,
        sheet::styled(
            "wheel.diagram",
            Node {
                width: px(round::SIZE as f32),
                height: px(round::SIZE as f32),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let picture = commands
        .spawn((
            Round,
            crate::bevy_shell::ui::window_layout::ContentMenu,
            RelativeCursorPosition::default(),
            sheet::styled(
                "wheel.round",
                Node {
                    position_type: PositionType::Absolute,
                    width: px(round::SIZE as f32),
                    height: px(round::SIZE as f32),
                    ..default()
                },
            ),
            ChildOf(middle),
        ))
        .observe(clicked)
        .id();
    let over = |commands: &mut Commands| {
        let node = sheet::styled(
            "wheel.round.layer",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
        );
        let layer = group(commands, middle, node);
        commands.entity(layer).try_insert(Pickable::IGNORE);
        layer
    };
    let icons = over(commands);
    let corners = over(commands);
    let right = column(commands, 213.);
    let gains = group(
        commands,
        right,
        sheet::styled(
            "wheel.gains",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    // The vessels stand between the conviction and the revelation perks, where `show_gains`
    // leaves their room.
    let vessels = group(
        commands,
        right,
        sheet::styled(
            "wheel.gains.vessels",
            Node {
                position_type: PositionType::Absolute,
                top: px(DEDICATION + CONVICTION + 10.),
                ..default()
            },
        ),
    );
    View {
        round: picture,
        look: None,
        icons: Region::new(icons),
        corners: Region::new(corners),
        chosen: Region::new(chosen),
        steps: Region::new(steps),
        information: Region::new(information),
        book: Region::new(book),
        gains: Region::new(gains),
        vessels: Region::new(vessels),
    }
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw, images: &mut Assets<Image>) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        self.picture(commands, draw, images);
        let corners = self.corners.entity;
        let next = (0..4)
            .map(|domain| {
                (
                    stage(panel, domain),
                    state.pick == Pick::Perk(domain),
                    diagram::metadata(panel)
                        .and_then(|reply| reply.revelations.get(domain))
                        .map_or_else(String::new, |perk| perk.name.clone()),
                )
            })
            .collect();
        let dressed = diagram::metadata(panel)
            .zip(state.faces.as_ref())
            .is_some_and(|(reply, faces)| faces.has_corners(&reply.vocation));
        self.corners
            .show(commands, (dressed, next), |commands, (dressed, perks)| {
                for (domain, (stage, selected, name)) in perks.iter().enumerate() {
                    if !name.is_empty() {
                        if *dressed {
                            dressed_corner(commands, skins, corners, domain, (*stage, name));
                        } else {
                            corner(commands, skins, corners, domain, (*stage, *selected, name));
                        }
                    }
                }
            });
        let column = self.chosen.entity;
        self.chosen
            .show(commands, chosen(panel, state), |commands, chosen| {
                show_chosen(commands, draw, column, chosen);
            });
        let column = self.steps.entity;
        self.steps
            .show(commands, steps(panel, state), |commands, steps| {
                show_steps(commands, skins, column, steps);
            });
        let column = self.information.entity;
        self.information.show(
            commands,
            information(panel, state),
            |commands, information| {
                if !information.presets {
                    show_information(commands, skins, column, information);
                }
            },
        );
        let rows = presets_of(panel);
        let next = Book {
            presets: state.presets,
            changed: panel.dirty(),
            current: rows
                .iter()
                .position(|(name, _)| *name == panel.preset_fields[0]),
            rows,
            editable: changeable(panel, state)
                && diagram::metadata(panel).is_some_and(|r| r.eligible),
            vessels: (0..panel.vessel_slot_count())
                .filter(|slot| panel.preset_vessel_change(*slot).is_some())
                .collect(),
        };
        let column = self.book.entity;
        self.book.show(commands, next, |commands, book| {
            if book.presets {
                show_book(commands, skins, column, book);
            }
        });
        let column = self.gains.entity;
        self.gains
            .show(commands, gains(panel, state), |commands, gains| {
                show_gains(commands, skins, column, gains);
            });
        let vessels = wording::vessels(panel);
        let next = Holders {
            summary: state.summary,
            vessels: vessels
                .iter()
                .enumerate()
                .map(|(slot, vessel)| {
                    (
                        vessel.quality,
                        vessel.open,
                        u8::try_from(slot).is_ok_and(|slot| state.pick == Pick::Vessel(slot)),
                        vessel.hint(panel),
                    )
                })
                .collect(),
            gems: vessels
                .iter()
                .map(|vessel| {
                    let gem = wording::gem(panel, vessel.gem?)?;
                    Some(gem.quality)
                })
                .collect(),
        };
        let column = self.vessels.entity;
        self.vessels.show(commands, next, |commands, shown| {
            if !shown.summary {
                let holder = boxed(
                    commands,
                    skins,
                    column,
                    tr!("Vessels"),
                    Vec2::new(213., VESSELS),
                );
                vessels::tiles(commands, draw, holder, &shown.vessels, &shown.gems);
            }
        });
    }

    fn picture(&mut self, commands: &mut Commands, draw: &Draw, images: &mut Assets<Image>) {
        let (panel, state) = (draw.panel, draw.state);
        let reply = diagram::metadata(panel).filter(|reply| reply.nodes.len() == 36);
        let look = round::Look {
            points: panel.points,
            open: reply.map_or([false; 36], |reply| {
                let open = diagram::open(reply, &panel.points);
                std::array::from_fn(|index| {
                    open[index] && reply.unlock_points >= reply.nodes[index].minimum_points
                })
            }),
            vessels: std::array::from_fn(|index| {
                reply.is_some_and(|reply| model::is_vessel_node(&reply.nodes[index].name))
            }),
            selected: match state.pick {
                Pick::Slice(slice) => Some(slice),
                _ => None,
            },
            hover: state.hover,
        };
        let corners: Vec<_> = facts::gains(panel, state)
            .revelations
            .iter()
            .enumerate()
            .map(|(domain, (_, points, wanted, stage))| round::art::Corner {
                stage: *stage,
                share: u8::try_from(points.min(wanted) * 255 / (*wanted).max(1)).unwrap_or(255),
                selected: state.pick == Pick::Perk(domain),
            })
            .collect();
        let faces = reply.zip(state.faces.as_ref());
        let icons = faces
            .filter(|(reply, faces)| faces.fits(&reply.vocation))
            .map(|(reply, _)| art::slices(reply))
            .unwrap_or_default();
        let next = (look, corners);
        if self.look.as_ref() != Some(&next) {
            let (look, corners) = &next;
            let picture = faces
                .and_then(|(reply, faces)| faces.draw(&reply.vocation, look, corners))
                .unwrap_or_else(|| round::draw(look));
            commands
                .entity(self.round)
                .try_insert(ImageNode::new(images.add(picture)));
            self.look = Some(next);
        }
        let layer = self.icons.entity;
        self.icons.show(commands, icons, |commands, icons| {
            for (index, icons) in icons.iter().enumerate() {
                art::slice(commands, draw.skins, layer, index, *icons);
            }
        });
    }
}

/// The corner whose disc, ornament and mark stand in the picture: only its button and icon.
fn dressed_corner(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    domain: usize,
    (stage, name): (usize, &str),
) {
    let entity = corner_button(commands, parent, domain, name);
    let caption = Picture::Letters(STAGES[stage.min(3)].into(), Color::WHITE);
    let icon = match art::revelation(name) {
        Some(icon) => Picture::Local(icon, Box::new(caption)),
        None => caption,
    };
    parts::picture(commands, skins, entity, &icon, 34.);
}

/// The round button of a revelation perk in a corner of the picture.
fn corner(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    domain: usize,
    (stage, selected, name): (usize, bool, &str),
) {
    let [red, green, blue] = round::COLORS[domain];
    let ground = if stage > 0 {
        Color::srgb_u8(red, green, blue)
    } else {
        Color::srgb_u8(red / 4, green / 4, blue / 4)
    };
    let entity = corner_button(commands, parent, domain, name);
    commands.entity(entity).try_insert((
        BackgroundColor(ground),
        BorderColor::all(if selected {
            Color::WHITE
        } else {
            Color::srgb_u8(16, 16, 16)
        }),
    ));
    label(
        commands,
        skins,
        entity,
        STAGES[stage.min(3)],
        Some(Color::WHITE),
    );
}

const STAGES: [&str; 4] = ["-", "I", "II", "III"];

fn corner_button(commands: &mut Commands, parent: Entity, domain: usize, name: &str) -> Entity {
    let (left, top) = DOMAIN_CORNERS[domain];
    let edge = |near: bool| if near { px(18.) } else { px(522. - 18. - 46.) };
    commands
        .spawn((
            bevy::ui_widgets::Button,
            Control(Kind::Perk(domain)),
            HoverText(name.to_owned()),
            sheet::styled(
                "wheel.domain",
                Node {
                    position_type: PositionType::Absolute,
                    left: edge(left),
                    top: edge(top),
                    border_radius: BorderRadius::all(percent(50.)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .observe(activate)
        .id()
}

fn show_chosen(commands: &mut Commands, draw: &Draw, column: Entity, chosen: &Chosen) {
    let skins = draw.skins;
    let tint = Color::srgb_u8(74, 116, 74);
    match chosen {
        Chosen::Nothing(text) => {
            label(commands, skins, column, text.clone(), Some(DIM));
        }
        Chosen::Slice {
            points,
            capacity,
            dedication,
            conviction,
            details,
        } => {
            progress(
                commands,
                skins,
                column,
                (u64::from(*points), u64::from(*capacity)),
                &format!("{points} / {capacity}"),
                tint,
            );
            let area = scrolling(commands, column);
            let given = if *points > 0 { ACTIVE } else { DIM };
            label(commands, skins, area, tr!("Dedication Perk"), None);
            label(
                commands,
                skins,
                area,
                lfmt!("Each point: {}", dedication.join(", ")),
                Some(given),
            );
            let full = if points == capacity { ACTIVE } else { DIM };
            label(commands, skins, area, tr!("Conviction Perk"), None);
            label(commands, skins, area, conviction.clone(), Some(full));
            for line in details {
                label(commands, skins, area, line.clone(), Some(full));
            }
        }
        Chosen::Vessel {
            slot,
            name,
            lines,
            gem,
            open,
        } => {
            let head = group(
                commands,
                column,
                sheet::styled(
                    "wheel.selection.vessel",
                    Node {
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            );
            if let Some(quality) = gem {
                parts::picture(commands, skins, head, &draw.gem(*quality), 32.);
            }
            label(commands, skins, head, name.clone(), None);
            let area = scrolling(commands, column);
            for line in lines {
                label(commands, skins, area, line.clone(), None);
            }
            button(
                commands,
                skins,
                column,
                Kind::ChangeGem(*slot),
                tr!("Change Gem"),
                100.,
                *open,
            );
        }
        Chosen::Perk {
            name,
            points,
            maximum,
            stages,
        } => {
            label(commands, skins, column, tr!("Revelation Perk"), None);
            progress(
                commands,
                skins,
                column,
                (u64::from(*points), u64::from(*maximum)),
                &format!("{points} / {maximum}"),
                tint,
            );
            label(commands, skins, column, name.clone(), None);
            let area = scrolling(commands, column);
            if !stages.iter().any(|(reached, ..)| *reached) {
                label(commands, skins, area, tr!("Locked"), Some(DIM));
            }
            for (reached, title, effects) in stages {
                let color = if *reached { ACTIVE } else { DIM };
                label(commands, skins, area, title.clone(), Some(color));
                for effect in effects {
                    label(commands, skins, area, effect.clone(), Some(color));
                }
            }
        }
    }
}

fn show_steps(commands: &mut Commands, skins: &Skins, column: Entity, steps: &Steps) {
    if steps.shown {
        let row = group(
            commands,
            column,
            sheet::styled(
                "wheel.steps.row",
                Node {
                    width: percent(100.),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        );
        // Two buttons at each end of the row.
        for (change, caption, width, enabled) in [
            (WheelChange::Empty, tr!("- Max"), 34., steps.remove),
            (WheelChange::Remove(1), "-1", 20., steps.remove),
            (WheelChange::Add(1), "+1", 20., steps.add),
            (WheelChange::Fill, tr!("+ Max"), 34., steps.add),
        ] {
            let entity = commands
                .spawn((
                    source::button(skins.buttons.clone(), width),
                    Step(change),
                    ChildOf(row),
                ))
                .observe(pressed)
                .id();
            commands.entity(entity).try_remove::<TabIndex>();
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(move |mut node| {
                    // A longer word makes its button wider.
                    node.width = auto();
                    node.min_width = px(width);
                    node.padding = px(2.).horizontal();
                    if change == WheelChange::Add(1) {
                        node.margin.left = auto();
                    }
                });
            if !enabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            }
            commands.spawn((
                source::button_caption(caption, skins.font.clone()),
                ChildOf(entity),
            ));
        }
    }
    let foot = commands
        .spawn((
            sheet::styled(
                "wheel.steps.points",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BorderColor::all(DIM),
            ChildOf(column),
        ))
        .id();
    if !steps.hint.is_empty() {
        commands
            .entity(foot)
            .try_insert(HoverText(steps.hint.clone()));
    }
    label(
        commands,
        skins,
        foot,
        tr!("Available Promotion Points"),
        None,
    );
    label(commands, skins, foot, steps.left.clone(), None);
}

/// The two tabs of the lower box; OTClient shows the open one pressed.
fn switch(commands: &mut Commands, skins: &Skins, column: Entity, presets: bool) {
    let row = group(
        commands,
        column,
        sheet::styled(
            "wheel.switch",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    for (information, caption) in [(true, tr!("Information")), (false, tr!("Manage Presets"))] {
        let entity = button(
            commands,
            skins,
            row,
            Kind::Information(information),
            caption,
            99.,
            true,
        );
        if information != presets {
            commands.entity(entity).try_insert(Checked);
        }
    }
}

fn show_information(commands: &mut Commands, skins: &Skins, column: Entity, shown: &Information) {
    switch(commands, skins, column, false);
    let text = group(
        commands,
        column,
        sheet::styled(
            "wheel.information",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    if let Some(slice) = &shown.slice {
        for line in slice {
            label(commands, skins, text, line.clone(), None);
        }
    } else {
        label(
            commands,
            skins,
            text,
            tr!("Fill or empty a slice with a\nright-click."),
            Some(DIM),
        );
    }
    button(
        commands,
        skins,
        column,
        Kind::GiftStatus,
        oteryn_client_ui::tr!("Gift of Life status"),
        140.,
        !shown.waiting,
    );
    for line in &shown.gift {
        label(commands, skins, column, line.clone(), None);
    }
    button(
        commands,
        skins,
        column,
        Kind::Refresh,
        oteryn_client_ui::tr!("Refresh"),
        64.,
        !shown.waiting,
    );
}

fn show_book(commands: &mut Commands, skins: &Skins, column: Entity, book: &Book) {
    use presets::Action;
    switch(commands, skins, column, true);
    let selected = book.current.is_some();
    for row in [
        [
            (Action::New, tr!("New"), book.editable),
            (Action::Rename, tr!("Rename"), selected && book.editable),
            (
                Action::Delete,
                tr!("Delete"),
                selected && book.editable && book.rows.len() > 1,
            ),
        ],
        [
            (Action::Save, tr!("Apply"), selected && book.editable),
            (Action::Import, tr!("Import"), book.editable),
            (Action::Export, tr!("Export"), true),
        ],
    ] {
        let line = group(
            commands,
            column,
            sheet::styled(
                "wheel.presets.row",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        for (action, caption, enabled) in row {
            button(
                commands,
                skins,
                line,
                Kind::Preset(action),
                caption,
                65.,
                enabled,
            );
        }
    }
    let head = group(
        commands,
        column,
        sheet::styled(
            "wheel.presets.head",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    label(commands, skins, head, tr!("Name"), None);
    label(commands, skins, head, tr!("Points"), None);
    let holder = group(
        commands,
        column,
        sheet::styled(
            "wheel.presets.list",
            Node {
                width: percent(100.),
                height: px(if book.vessels.is_empty() { 150. } else { 100. }),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let list = list(
        commands,
        holder,
        ListSpec {
            cells: Cells::Rows(16.),
            count: book.rows.len(),
            selected: book.current,
            remember: Some(("wheel", 1)),
        },
    );
    commands
        .entity(list)
        .observe(presets::row)
        .observe(presets::chosen);
    let line = group(
        commands,
        column,
        sheet::styled(
            "wheel.presets.vessels",
            Node {
                width: percent(100.),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ),
    );
    for slot in &book.vessels {
        let entity = button(
            commands,
            skins,
            line,
            Kind::PresetVessel(*slot),
            &lfmt!("Vessel {}", slot + 1),
            65.,
            book.editable && !book.changed,
        );
        commands
            .entity(entity)
            .try_insert(HoverText(lfmt!("Apply preset to vessel {}", slot + 1)));
    }
}

fn show_gains(commands: &mut Commands, skins: &Skins, column: Entity, gains: &Gains) {
    let none = |text: &[String]| -> Vec<String> {
        if text.is_empty() {
            vec![tr!("None").into()]
        } else {
            text.to_vec()
        }
    };
    let revelations: Vec<String> = gains
        .revelations
        .iter()
        .map(|(name, points, wanted, stage)| {
            if *stage == 0 {
                lfmt!(
                    "{name}: Locked ({points} / {wanted})",
                    name = name,
                    points = points,
                    wanted = wanted
                )
            } else {
                lfmt!(
                    "{name}: Stage {stage} ({points} / {wanted})",
                    name = name,
                    stage = stage,
                    points = points,
                    wanted = wanted
                )
            }
        })
        .collect();
    let boxes = if gains.summary {
        let mut all = vec![tr!("Dedication Perks").to_owned()];
        all.extend(none(&gains.dedication));
        all.extend([String::new(), tr!("Conviction Perks").to_owned()]);
        all.extend(none(&gains.conviction));
        all.extend([String::new(), tr!("Revelation Perks").to_owned()]);
        all.extend(none(&revelations));
        vec![(tr!("Summary"), 522., all)]
    } else {
        vec![
            (tr!("Dedication Perks"), DEDICATION, none(&gains.dedication)),
            (tr!("Conviction Perks"), CONVICTION, none(&gains.conviction)),
            (tr!("Revelation Perks"), REVELATION, none(&revelations)),
        ]
    };
    for (index, (title, height, lines)) in boxes.into_iter().enumerate() {
        let holder = boxed(commands, skins, column, title, Vec2::new(213., height));
        let area = scrolling(commands, holder);
        for line in lines {
            label(commands, skins, area, line, None);
        }
        if index == 1 {
            let room = sheet::styled(
                "wheel.gains.room",
                Node {
                    height: px(VESSELS),
                    flex_shrink: 0.,
                    ..default()
                },
            );
            group(commands, column, room);
        }
        if index == 0 {
            let caption = if gains.summary { "-" } else { "+" };
            let fold = button(commands, skins, column, Kind::Fold, caption, 14., true);
            commands
                .entity(fold)
                .try_insert((
                    HoverText(tr!("Switch between the lists and the summary").into()),
                    if gains.summary {
                        crate::bevy_shell::local_art::controls::MINIMISE
                    } else {
                        crate::bevy_shell::local_art::controls::MAXIMISE
                    },
                ))
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.position_type = PositionType::Absolute;
                    node.right = px(3.);
                    node.top = px(2.);
                    node.height = px(14.);
                });
        }
    }
}

/// The left button chooses a slice. The right one fills it: Alt by 1, Shift by 50, Ctrl by 100,
/// alone as far as the points go; a slice that takes no more is emptied.
fn clicked(
    event: On<PointerClick>,
    rounds: Query<&RelativeCursorPosition, With<Round>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Some(slice) = rounds.get(event.entity).ok().and_then(slice_under) else {
        return;
    };
    match event.button {
        PointerButton::Primary => {}
        PointerButton::Secondary => {
            let held =
                |pair: [KeyCode; 2]| keys.as_ref().is_some_and(|keys| keys.any_pressed(pair));
            let amount = if held([KeyCode::AltLeft, KeyCode::AltRight]) {
                Some(1)
            } else if held([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
                Some(50)
            } else if held([KeyCode::ControlLeft, KeyCode::ControlRight]) {
                Some(100)
            } else {
                None
            };
            if state.saving.is_none()
                && let Some(link) = acting(&owner, &state)
            {
                link.wheel_slice_click(slice, amount);
            }
        }
        _ => return,
    }
    state.pick = Pick::Slice(slice);
    state.touched = true;
}

/// "+1" and "-1" act on the press and repeat while held; "Max" acts once.
fn pressed(
    event: On<PointerPress>,
    steps: Query<&Step, Without<InteractionDisabled>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    let Ok(Step(change)) = steps.get(event.entity) else {
        return;
    };
    state.hold = matches!(change, WheelChange::Add(_) | WheelChange::Remove(_))
        .then(|| (*change, time.elapsed() + HOLD));
    step(&owner, &mut state, *change);
}
