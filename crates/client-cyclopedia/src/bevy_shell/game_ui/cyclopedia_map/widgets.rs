//! The areas of `tab/map/map.otui` in the body of the Cyclopedia window.
use super::{
    super::{
        art,
        cyclopedia_frame::{comma, frame},
        cyclopedia_navigation::Subject,
        parts::{AmountSpec, HoverText, amount, check_box, combo, scrollbar},
    },
    *,
};
use bevy::ui_widgets::{
    ScrollArea, Slider, SliderRange, SliderStep, SliderThumb, SliderValue, TrackClick,
};
use std::sync::Arc;

/// The widgets the tab changes while it is open.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub overlay: Entity,
    pub map: Entity,
    pub ground: Entity,
    pub tint: Entity,
    pub marks: Entity,
    pub cross: Entity,
    pub bars: [Entity; 2],
    pub empty: Entity,
    pub separator: Entity,
    pub slider: Entity,
    pub thumb: Entity,
    pub strip: Entity,
    pub floor: Entity,
    pub region: Entity,
    pub subarea: Entity,
    pub status: Entity,
    pub speed: Entity,
    pub notice: Entity,
    pub amount: Entity,
}

const LEFT: f32 = 168.;
/// The marks in OTClient's order, where NPCs and houses stand between the player's icons.
const ORDER: [u8; MARKS as usize] = [
    0, 1, 2, 3, 4, QUEST, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, PERSONAL, 15, 16, 17, 18, 19,
];
/// The points of the rose with their places on it.
const ROSE: [(&str, i32, i32, [f32; 4]); 8] = [
    ("n", 0, -1, [14., 0., 15., 8.]),
    ("ne", 1, -1, [28., 0., 15., 15.]),
    ("e", 1, 0, [35., 14., 8., 15.]),
    ("se", 1, 1, [28., 28., 15., 15.]),
    ("s", 0, 1, [14., 35., 15., 8.]),
    ("sw", -1, 1, [0., 28., 15., 15.]),
    ("w", -1, 0, [0., 14., 8., 15.]),
    ("nw", -1, -1, [0., 0., 15., 15.]),
];

fn sunken() -> (BackgroundColor, BorderColor) {
    let [dark, light] = [Color::srgb_u8(20, 20, 20), Color::srgb_u8(116, 117, 117)];
    (
        BackgroundColor(Color::srgb_u8(65, 65, 65)),
        BorderColor {
            top: dark,
            left: dark,
            right: light,
            bottom: light,
        },
    )
}
fn absolute([left, top, width, height]: [f32; 4]) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(width),
        height: px(height),
        ..default()
    }
}

struct Build<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    skins: &'a Skins,
}
impl Build<'_, '_, '_> {
    fn node(&mut self, parent: Entity, node: Node) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }
    /// A line of controls with the given space between them.
    fn row(&mut self, parent: Entity, gap: f32) -> Entity {
        self.node(
            parent,
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(gap),
                align_items: AlignItems::Center,
                ..default()
            },
        )
    }
    fn text(&mut self, parent: Entity, value: &str) -> Entity {
        self.commands
            .spawn((
                source::text(value, source::font(self.skins.font.clone(), false)),
                ChildOf(parent),
            ))
            .id()
    }
    /// A heading in the middle of its column.
    fn heading(&mut self, parent: Entity, value: &str, [above, below]: [f32; 2]) {
        self.commands
            .spawn((
                source::text(value, source::font(self.skins.font.clone(), false)),
                Node {
                    align_self: AlignSelf::Center,
                    flex_shrink: 0.,
                    margin: UiRect::vertical(px(0.))
                        .with_top(px(above))
                        .with_bottom(px(below)),
                    ..default()
                },
                ChildOf(parent),
            ))
            .try_insert(TextColor(Color::srgb_u8(190, 190, 190)));
    }
    /// A text that wraps in its column.
    fn paragraph(&mut self, parent: Entity, name: &'static str) -> Entity {
        let text = self.text(parent, "");
        self.commands.entity(text).try_insert((
            Name::new(name),
            TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ));
        text
    }
    /// A framed group of the left column with its title.
    fn group(&mut self, parent: Entity, title: &str, height: Val) -> Entity {
        let light = Color::srgb_u8(116, 117, 117);
        let dark = Color::srgb_u8(20, 20, 20);
        let group = self
            .commands
            .spawn((
                Node {
                    width: percent(100.),
                    height,
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    border: px(1.).all(),
                    padding: UiRect::axes(px(7.), px(0.)),
                    ..default()
                },
                BorderColor {
                    top: light,
                    left: light,
                    right: dark,
                    bottom: dark,
                },
                ChildOf(parent),
            ))
            .id();
        let title = self.text(group, title);
        self.commands.entity(title).try_insert((
            TextColor(Color::srgb_u8(146, 146, 146)),
            Node {
                align_self: AlignSelf::Center,
                margin: UiRect::top(px(3.)),
                height: px(16.),
                flex_shrink: 0.,
                ..default()
            },
        ));
        group
    }
    fn check(&mut self, parent: Entity, value: &str, control: Control) -> Entity {
        let row = check_box(self.commands, self.skins, parent, value, false);
        self.commands
            .entity(row)
            .try_insert(control)
            .observe(ticked);
        row
    }
    fn button(&mut self, parent: Entity, value: &str, control: Control) {
        let button = self
            .commands
            .spawn((
                source::button(self.skins.buttons.clone(), 66.),
                control,
                ChildOf(parent),
            ))
            .observe(pressed)
            .id();
        self.commands.spawn((
            source::button_caption(value, self.skins.font.clone()),
            ChildOf(button),
        ));
    }
    /// A part of a picture that acts as a button.
    fn zone(&mut self, parent: Entity, name: String, node: Node, control: Control) {
        self.commands
            .spawn((
                Name::new(name),
                bevy::ui_widgets::Button,
                node,
                control,
                ChildOf(parent),
            ))
            .observe(pressed);
    }
    fn marks(&mut self, parent: Entity) {
        let area = self
            .commands
            .spawn((
                Node {
                    width: percent(100.),
                    height: px(110.),
                    flex_shrink: 0.,
                    border: px(1.).all(),
                    ..default()
                },
                sunken(),
                ChildOf(parent),
            ))
            .id();
        let grid = self.node(
            area,
            Node {
                width: percent(100.),
                padding: UiRect::new(px(4.), px(0.), px(4.), px(0.)),
                flex_wrap: FlexWrap::Wrap,
                align_content: AlignContent::FlexStart,
                column_gap: px(4.),
                row_gap: px(4.),
                ..default()
            },
        );
        for mark in ORDER {
            let button = self
                .commands
                .spawn((
                    source::button(self.skins.buttons.clone(), 17.),
                    Name::new(format!("cyclopedia.map.mark.{mark}")),
                    Control::Mark(mark),
                    ChildOf(grid),
                ))
                .observe(pressed)
                .id();
            self.commands
                .entity(button)
                .entry::<Node>()
                .and_modify(|mut node| node.height = px(17.));
            let hint = match mark {
                QUEST => caption("Quest marks"),
                PERSONAL => caption("Own quest marks"),
                _ => "",
            };
            if !hint.is_empty() {
                self.commands
                    .entity(button)
                    .try_insert(HoverText(hint.into()));
            }
            overlay::symbol(self.commands, button, mark);
        }
        let all = self.check(area, caption("Show All"), Control::ShowAll);
        self.commands
            .entity(all)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.position_type = PositionType::Absolute;
                node.left = px(5.);
                node.bottom = px(5.);
            });
    }
    /// The choice of the view and the visibility of the floors below.
    fn views(&mut self, parent: Entity) -> [Entity; 3] {
        let area = self
            .commands
            .spawn((
                Node {
                    width: percent(100.),
                    height: px(85.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    border: px(1.).all(),
                    padding: UiRect::axes(px(6.), px(5.)),
                    ..default()
                },
                sunken(),
                ChildOf(parent),
            ))
            .id();
        self.check(area, caption("Surface View"), Control::Surface);
        self.check(area, caption("Map View"), Control::Map);
        self.node(
            area,
            Node {
                flex_grow: 1.,
                ..default()
            },
        );
        let label = self.text(area, caption("Level separator"));
        let slider = self
            .commands
            .spawn((
                Name::new("cyclopedia.map.separator"),
                Slider {
                    track_click: TrackClick::Snap,
                    ..default()
                },
                SliderRange::new(0., 100.),
                SliderValue(100.),
                SliderStep(1.),
                bevy::input_focus::tab_navigation::TabIndex(0),
                source::frame(self.skins.inset.clone(), [1.; 4]),
                Node {
                    width: percent(100.),
                    height: px(14.),
                    margin: UiRect::top(px(4.)),
                    flex_shrink: 0.,
                    ..default()
                },
                ChildOf(area),
            ))
            .observe(separated)
            .id();
        // The thumb's left edge runs over the track less the thumb's width.
        let travel = self
            .commands
            .spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0.),
                    right: px(8.),
                    height: percent(100.),
                    ..default()
                },
                ChildOf(slider),
            ))
            .id();
        let thumb = self
            .commands
            .spawn((
                SliderThumb,
                source::frame(self.skins.buttons.up.clone(), [1.; 4]),
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(100.),
                    width: px(8.),
                    height: percent(100.),
                    ..default()
                },
                ChildOf(travel),
            ))
            .id();
        [label, slider, thumb]
    }
    /// The rose with the zoom buttons below it, and the floors beside it.
    fn navigation(&mut self, parent: Entity, floors: Option<Handle<Image>>) -> [Entity; 2] {
        let row = self.node(
            parent,
            Node {
                width: percent(100.),
                height: px(67.),
                margin: UiRect::top(px(11.)),
                justify_content: JustifyContent::Center,
                column_gap: px(22.),
                ..default()
            },
        );
        let side = self.node(
            row,
            Node {
                width: px(43.),
                height: px(67.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
        );
        let font = &self.skins.font;
        let rose = art::fixed(self.commands, font, "minimap-rose", Vec2::splat(43.));
        self.commands.entity(rose).try_insert(ChildOf(side));
        let points = self.node(rose, absolute([0., 0., 43., 43.]));
        for (name, x, y, place) in ROSE {
            let name = format!("cyclopedia.map.rose.{name}");
            self.zone(points, name, absolute(place), Control::Rose(x, y));
        }
        let zooms = self.node(
            side,
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
        );
        for (name, key, step) in [
            ("cyclopedia.map.zoom.out", "minimap-zoom-out", -1),
            ("cyclopedia.map.zoom.in", "minimap-zoom-in", 1),
        ] {
            let button = art::fixed(self.commands, &self.skins.font, key, Vec2::splat(20.));
            self.commands
                .entity(button)
                .try_insert((
                    Name::new(name),
                    bevy::ui_widgets::Button,
                    Control::Zoom(step),
                    ChildOf(zooms),
                ))
                .observe(pressed);
        }
        let strip = self
            .commands
            .spawn((
                Node {
                    width: px(14.),
                    height: px(67.),
                    flex_shrink: 0.,
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        match floors {
            Some(image) => self
                .commands
                .entity(strip)
                .try_insert(ImageNode::new(image).with_rect(show::floor_clip(SEA))),
            None => self
                .commands
                .entity(strip)
                .try_insert(BackgroundColor(Color::srgb_u8(26, 26, 26))),
        };
        for (name, top, step) in [("up", 0., -1), ("down", 33.5, 1)] {
            self.zone(
                strip,
                format!("cyclopedia.map.floor.{name}"),
                absolute([0., top, 14., 33.5]),
                Control::Floor(step),
            );
        }
        let mark = self
            .commands
            .spawn((
                Name::new("cyclopedia.map.floor"),
                absolute([17., 0., 5., 2.]),
                BackgroundColor(Color::srgb_u8(190, 190, 190)),
                Pickable::IGNORE,
                ChildOf(strip),
            ))
            .id();
        [strip, mark]
    }
}

pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    floors: Option<Handle<Image>>,
    gold: u32,
) -> View {
    let shown = frame(
        commands,
        skins,
        "cyclopedia_map",
        generation,
        (Subject::Map, None),
    );
    let mut build = Build { commands, skins };
    let body = build.node(
        shown.body,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            column_gap: px(7.),
            ..default()
        },
    );
    let left = build
        .commands
        .spawn((
            Node {
                width: px(LEFT),
                height: percent(100.),
                flex_shrink: 0.,
                border: px(1.).all(),
                ..default()
            },
            sunken(),
            ChildOf(body),
        ))
        .id();
    let column = build
        .commands
        .spawn((
            ScrollArea,
            ScrollPosition::default(),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                height: percent(100.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(left),
        ))
        .id();
    scrollbar(build.commands, left, column);

    let display = build.group(column, caption("Display"), px(280.));
    build.heading(display, caption("Filter Marks"), [2., 3.]);
    build.marks(display);
    build.heading(display, caption("Views"), [8., 4.]);
    let [separator, slider, thumb] = build.views(display);
    let navigation = build.group(column, caption("Navigation"), px(108.));
    let [strip, floor] = build.navigation(navigation, floors);

    let exploration = build.group(column, caption("Exploration"), auto());
    let space = build.node(
        exploration,
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(4.),
            padding: UiRect::vertical(px(5.)),
            ..default()
        },
    );
    let region = combo(
        build.commands,
        skins,
        space,
        vec![caption("All regions").into()],
        0,
        136.,
    );
    build
        .commands
        .entity(region)
        .try_insert(Name::new("cyclopedia.map.region"))
        .observe(region_chosen);
    let subarea = combo(
        build.commands,
        skins,
        space,
        vec![caption("All subareas").into()],
        0,
        136.,
    );
    build
        .commands
        .entity(subarea)
        .try_insert(Name::new("cyclopedia.map.subarea"))
        .observe(subarea_chosen);
    build.check(space, caption("Show every area"), Control::Areas);
    let status = build.paragraph(space, "cyclopedia.map.status");
    let speed = build.paragraph(space, "cyclopedia.map.speed");
    let notice = build.paragraph(space, "cyclopedia.map.notice");
    for buttons in [
        [("Status", Intent::Query), ("Start", Intent::Start)],
        [("Find POI", Intent::Find), ("Reset POIs", Intent::Shuffle)],
    ] {
        let row = build.row(space, 4.);
        for (label, intent) in buttons {
            build.button(row, caption(label), Control::Explore(intent));
        }
    }
    let amount = amount(
        build.commands,
        skins,
        space,
        AmountSpec {
            min: 1,
            max: 10_000_000,
            value: gold,
            step: 1_000,
            total: Arc::new(|gold: u32| format!("{} {}", comma(gold.into()), caption("gold"))),
        },
    );
    build
        .commands
        .entity(amount)
        .try_insert(Name::new("cyclopedia.map.gold"))
        .observe(gold_changed);
    let row = build.row(space, 4.);
    build.button(row, caption("Donate"), Control::Explore(Intent::Donate));
    build.button(row, caption("Raid Warnings"), Control::Raids);

    let field = build
        .commands
        .spawn((
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                height: percent(100.),
                border: px(1.).all(),
                ..default()
            },
            sunken(),
            ChildOf(body),
        ))
        .id();
    let map = build
        .commands
        .spawn((
            Name::new("cyclopedia.map.view"),
            crate::bevy_shell::ui::window_layout::ContentWheel,
            crate::bevy_shell::ui::window_layout::ContentMenu,
            RelativeCursorPosition::default(),
            Node {
                width: percent(100.),
                height: percent(100.),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::BLACK),
            ChildOf(field),
        ))
        .observe(grabbed)
        .observe(dragged)
        .observe(released)
        .observe(wheel)
        .observe(clicked)
        .id();
    let mut layer = |name: &'static str| {
        build
            .commands
            .spawn((
                Name::new(name),
                absolute([0.; 4]),
                Pickable::IGNORE,
                ChildOf(map),
            ))
            .id()
    };
    let ground = layer("cyclopedia.map.ground");
    let tint = layer("cyclopedia.map.tint");
    let marks = layer("cyclopedia.map.marks");
    let cross = layer("cyclopedia.map.player");
    for picture in [ground, tint] {
        build
            .commands
            .entity(picture)
            .try_insert(ImageNode::default());
    }
    let bars = [[4., 0., 3., 11.], [0., 4., 11., 3.]].map(|bar| {
        build
            .commands
            .spawn((
                absolute(bar),
                BackgroundColor(Color::WHITE),
                Pickable::IGNORE,
                ChildOf(cross),
            ))
            .id()
    });
    let empty = build.text(map, "");
    build.commands.entity(empty).try_insert((
        Name::new("cyclopedia.map.empty"),
        Pickable::IGNORE,
        Node {
            margin: auto().all(),
            ..default()
        },
    ));
    View {
        overlay: shown.overlay,
        map,
        ground,
        tint,
        marks,
        cross,
        bars,
        empty,
        separator,
        slider,
        thumb,
        strip,
        floor,
        region,
        subarea,
        status,
        speed,
        notice,
        amount,
    }
}
