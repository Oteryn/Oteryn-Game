//! The tab with the round picture: the chosen slice, information and presets at the left, the
//! perks the build gives at the right.
mod facts;
mod words;
use super::{
    parts::{Cells, HoverText, ListSpec, LocalPicture, list, progress},
    shell::{DIM, boxed, button, explained, explained_box, group, help_sign, label, scrolling},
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
use facts::{
    Book, Chosen, Detail, Gains, Information, Slice, Steps, chosen, gains, information, stage,
    steps,
};
use oteryn_client_ui_bevy as source;
use words::Row;
pub use words::{AUGMENTS, about, stage_effects};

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
    /// What the vessels and their gems give together.
    sums: Vec<String>,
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
    let chosen = group(commands, selection, sheet::named("wheel.selection"));
    let steps = group(commands, selection, sheet::named("wheel.selection.steps"));
    let below = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::named("wheel.lower"),
            ChildOf(left),
        ))
        .id();
    // Only one of the two is ever filled; an empty one takes no room.
    let part = |commands: &mut Commands| group(commands, below, sheet::named("wheel.lower.part"));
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
        let node = sheet::named("wheel.round.layer");
        let layer = group(commands, middle, node);
        commands.entity(layer).try_insert(Pickable::IGNORE);
        layer
    };
    let icons = over(commands);
    let corners = over(commands);
    let right = column(commands, 213.);
    let gains = group(commands, right, sheet::named("wheel.gains"));
    // The vessels stand between the conviction and the revelation perks, where `show_gains`
    // leaves their room.
    let vessels = group(
        commands,
        right,
        sheet::styled(
            "wheel.gains.vessels",
            Node {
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
            sums: facts::vessels(panel),
        };
        let column = self.vessels.entity;
        self.vessels.show(commands, next, |commands, shown| {
            if !shown.summary {
                let holder = explained_box(
                    commands,
                    skins,
                    column,
                    tr!("Vessels"),
                    Vec2::new(213., VESSELS),
                    (words::vessel_help(), true),
                );
                vessels::tiles(commands, draw, holder, &shown.vessels, &shown.gems);
                let area = scrolling(commands, holder);
                for line in &shown.sums {
                    label(commands, skins, area, line.clone(), None);
                }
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
                    left: edge(left),
                    top: edge(top),
                    border_radius: BorderRadius::all(percent(50.)),
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .observe(activate)
        .id()
}

/// The green of a bar of points.
const TINT: Color = Color::srgb_u8(74, 116, 74);

/// The name of a kind of perk in the middle of its line, with the sign at the right end.
fn heading(commands: &mut Commands, skins: &Skins, parent: Entity, text: &str, help: &str) {
    let line = group(commands, parent, sheet::named("wheel.heading"));
    label(commands, skins, line, text, None);
    explained(commands, line, help);
    let place = group(commands, line, sheet::named("wheel.heading.sign"));
    help_sign(commands, place, help);
}

/// The points of a slice and what they give.
fn show_slice(commands: &mut Commands, skins: &Skins, column: Entity, slice: &Slice) {
    let (points, capacity) = (slice.points, slice.capacity);
    progress(
        commands,
        skins,
        column,
        (u64::from(points), u64::from(capacity)),
        &format!("{points} / {capacity}"),
        TINT,
    );
    let area = scrolling(commands, column);
    let given = if points > 0 { ACTIVE } else { DIM };
    let help = words::dedication_help();
    heading(commands, skins, area, tr!("Dedication Perk"), help);
    for line in &slice.dedication {
        let line = label(commands, skins, area, line.clone(), Some(given));
        explained(commands, line, &slice.each);
    }
    group(commands, area, sheet::named("wheel.heading.room"));
    let full = if points == capacity { ACTIVE } else { DIM };
    let help = words::conviction_help();
    heading(commands, skins, area, tr!("Conviction Perk"), help);
    let name = label(commands, skins, area, slice.conviction.clone(), Some(full));
    explained(commands, name, slice.about);
    for detail in &slice.details {
        show_detail(commands, skins, area, detail);
    }
}

/// A line of a perk, behind the picture of its level if it has one.
fn show_detail(commands: &mut Commands, skins: &Skins, area: Entity, detail: &Detail) {
    let color = if detail.reached { ACTIVE } else { DIM };
    let Some(level) = detail.level else {
        label(commands, skins, area, detail.text.clone(), Some(color));
        return;
    };
    let line = group(commands, area, sheet::named("wheel.level"));
    let number = Picture::Letters(wording::GRADES[level].into(), color);
    let icon = art::LEVELS[level.min(1)][usize::from(detail.reached)];
    let icon = Picture::Local(icon, Box::new(number));
    parts::picture(commands, skins, line, &icon, 11.);
    let text = group(commands, line, sheet::named("wheel.level.text"));
    let words = format!(": {}", detail.text);
    label(commands, skins, text, words, Some(color));
}

fn show_chosen(commands: &mut Commands, draw: &Draw, column: Entity, chosen: &Chosen) {
    let skins = draw.skins;
    match chosen {
        Chosen::Nothing(text) => {
            label(commands, skins, column, text.clone(), Some(DIM));
        }
        Chosen::Slice(slice) => show_slice(commands, skins, column, slice),
        Chosen::Vessel {
            slot,
            name,
            lines,
            gem,
            open,
        } => {
            let head = group(commands, column, sheet::named("wheel.selection.vessel"));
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
            about,
            points,
            maximum,
            stages,
            gift,
        } => {
            progress(
                commands,
                skins,
                column,
                (u64::from(*points), u64::from(*maximum)),
                &format!("{points} / {maximum}"),
                TINT,
            );
            let help = words::revelation_help();
            heading(commands, skins, column, tr!("Revelation Perk"), help);
            label(commands, skins, column, name.clone(), None);
            let area = scrolling(commands, column);
            if !about.is_empty() {
                label(commands, skins, area, *about, None);
            }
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
            if let Some(ready) = gift {
                button(
                    commands,
                    skins,
                    column,
                    Kind::GiftStatus,
                    oteryn_client_ui::tr!("Gift of Life status"),
                    140.,
                    *ready,
                );
            }
        }
    }
}

fn show_steps(commands: &mut Commands, skins: &Skins, column: Entity, steps: &Steps) {
    if steps.shown {
        let row = group(commands, column, sheet::named("wheel.steps.row"));
        // Two buttons at each end of the row, their words without the space of the sign.
        let empty = tr!("- Max").replacen("- ", "-", 1);
        let fill = tr!("+ Max").replacen("+ ", "+", 1);
        for (change, caption, width, enabled) in [
            (WheelChange::Empty, empty.as_str(), 34., steps.remove),
            (WheelChange::Remove(1), "-1", 34., steps.remove),
            (WheelChange::Add(1), "+1", 34., steps.add),
            (WheelChange::Fill, fill.as_str(), 34., steps.add),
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
            if matches!(change, WheelChange::Empty | WheelChange::Remove(_)) {
                explained(commands, entity, steps.kept);
            }
            commands.spawn((
                source::button_caption(caption, skins.font.clone()),
                ChildOf(entity),
            ));
        }
    }
    let foot = commands
        .spawn((
            sheet::named("wheel.steps.points"),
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

/// The two tabs of the lower box; the open one is pressed. The one of the presets has only its
/// picture.
fn switch(commands: &mut Commands, skins: &Skins, column: Entity, presets: bool) {
    let row = group(commands, column, sheet::named("wheel.switch"));
    let manage = tr!("Manage Presets");
    for (information, caption, width) in [(true, tr!("Information"), 163.), (false, "", 35.)] {
        let entity = button(
            commands,
            skins,
            row,
            Kind::Information(information),
            "",
            width,
            true,
        );
        if information {
            commands.spawn((
                source::tab_caption(caption, skins.font.clone()),
                ChildOf(entity),
            ));
        }
        commands
            .entity(entity)
            .entry::<Node>()
            .and_modify(|mut node| node.height = px(32.));
        if information {
            art::put(commands, skins, entity, art::SELECTION_TAB, [4., 1., 28.]);
        } else {
            commands.entity(entity).try_insert(HoverText(manage.into()));
            let letter = Picture::Letters("P".into(), ACTIVE);
            let icon = Picture::Local(art::PRESETS_TAB, Box::new(letter));
            parts::picture(commands, skins, entity, &icon, 29.);
        }
        if information != presets {
            commands.entity(entity).try_insert(Checked);
        }
    }
}

fn show_information(commands: &mut Commands, skins: &Skins, column: Entity, shown: &Information) {
    switch(commands, skins, column, false);
    let text = group(commands, column, sheet::named("wheel.information"));
    if let Some(slice) = &shown.slice {
        show_slice(commands, skins, text, slice);
    } else {
        if !shown.eligible {
            let color = sheet::text_color("wheel.warning").0;
            let line = label(commands, skins, text, words::not_eligible(), Some(color));
            commands.entity(line).try_insert(Name::new("wheel.warning"));
        }
        for line in &shown.gift {
            label(commands, skins, text, line.clone(), None);
        }
        button(
            commands,
            skins,
            text,
            Kind::Refresh,
            oteryn_client_ui::tr!("Refresh"),
            64.,
            !shown.waiting,
        );
    }
    let hint = tr!("Fill or empty a slice with a\nright-click.");
    let hint = label(commands, skins, column, hint, Some(DIM));
    explained(commands, hint, words::keys());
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
        let line = group(commands, column, sheet::named("wheel.presets.row"));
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
    let head = group(commands, column, sheet::named("wheel.presets.head"));
    label(commands, skins, head, tr!("Name"), None);
    label(commands, skins, head, tr!("Points"), None);
    let holder = group(
        commands,
        column,
        sheet::styled(
            "wheel.presets.list",
            Node {
                height: px(if book.vessels.is_empty() { 150. } else { 100. }),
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
    let line = group(commands, column, sheet::named("wheel.presets.vessels"));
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

/// A line of a list: the name at the left, the value at the right and a sign behind it.
fn show_row(commands: &mut Commands, skins: &Skins, area: Entity, row: &Row) {
    let line = group(commands, area, sheet::named("wheel.gain"));
    let name = group(commands, line, sheet::named("wheel.gain.name"));
    label(commands, skins, name, row.name.clone(), None);
    if !row.value.is_empty() {
        let value = label(commands, skins, line, row.value.clone(), None);
        commands.entity(value).try_insert(TextLayout::no_wrap());
    }
    let place = group(commands, line, sheet::named("wheel.gain.sign"));
    if !row.about.is_empty() {
        explained(commands, line, &row.about);
        help_sign(commands, place, &row.about);
    }
}

/// The revelation perks with their stage; the sign tells the points.
fn revelations(gains: &Gains) -> Vec<Row> {
    let mut rows: Vec<_> = gains
        .damage
        .map(words::damage_and_healing_row)
        .into_iter()
        .collect();
    for (name, points, wanted, stage) in &gains.revelations {
        let value = if *stage == 0 {
            tr!("Locked").to_owned()
        } else {
            words::stage(*stage)
        };
        let about = format!("{points} / {wanted}\n{}", words::about(name));
        rows.push(Row::new(name.as_str(), value, about.trim_end()));
    }
    rows
}

fn show_gains(commands: &mut Commands, skins: &Skins, column: Entity, gains: &Gains) {
    let revelations = revelations(gains);
    let boxes = if gains.summary {
        let heading = |text: &str, help: &str| Row::new(text, String::new(), help);
        let gap = || heading("", "");
        let mut all = vec![heading(tr!("Dedication Perks"), words::dedication_help())];
        all.extend(gains.dedication.iter().cloned());
        all.extend([
            gap(),
            heading(tr!("Conviction Perks"), words::conviction_help()),
        ]);
        all.extend(gains.conviction.iter().cloned());
        all.extend([gap(), heading(tr!("Vessels"), words::vessel_help())]);
        all.extend(gains.vessels.iter().map(|line| heading(line, "")));
        all.extend([
            gap(),
            heading(tr!("Revelation Perks"), words::revelation_help()),
        ]);
        all.extend(revelations);
        vec![(tr!("Summary"), 522., ("", false), all)]
    } else {
        vec![
            (
                tr!("Dedication Perks"),
                DEDICATION,
                (words::dedication_help(), false),
                gains.dedication.clone(),
            ),
            (
                tr!("Conviction Perks"),
                CONVICTION,
                (words::conviction_help(), true),
                gains.conviction.clone(),
            ),
            (
                tr!("Revelation Perks"),
                REVELATION,
                (words::revelation_help(), false),
                revelations,
            ),
        ]
    };
    for (index, (title, height, help, lines)) in boxes.into_iter().enumerate() {
        let size = Vec2::new(213., height);
        let holder = explained_box(commands, skins, column, title, size, help);
        let area = scrolling(commands, holder);
        for row in &lines {
            show_row(commands, skins, area, row);
        }
        if index == 1 {
            let room = sheet::styled(
                "wheel.gains.room",
                Node {
                    height: px(VESSELS),
                    ..default()
                },
            );
            group(commands, column, room);
        }
        if index == 0 {
            let fold = button(commands, skins, column, Kind::Fold, "", 14., true);
            let sign = if gains.summary { "-" } else { "+" };
            let sign = Picture::Letters(sign.into(), ACTIVE);
            let sum = Picture::Local(art::SUMMARY, Box::new(sign));
            parts::picture(commands, skins, fold, &sum, 8.);
            commands
                .entity(fold)
                .try_insert(HoverText(
                    tr!("Switch between the lists and the summary").into(),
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
