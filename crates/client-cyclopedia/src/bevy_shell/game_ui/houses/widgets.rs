//! The areas of `tab/house/house.otui` in the body of the Cyclopedia window.
use super::{
    captions::caption,
    rows::{Fact, SORTS, STATES, TOWNS},
    *,
};
use crate::bevy_shell::game_ui::{
    cyclopedia_frame::frame,
    cyclopedia_navigation::Subject,
    parts::{Cells, ListSpec, Picture, check_box, combo, list, picture},
};

/// The widgets the tab changes while it is open.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub overlay: Entity,
    /// The combo boxes for the town, the state and the order.
    pub above: [Entity; 3],
    pub kinds: [Entity; 2],
    pub map: Entity,
    pub card: Entity,
    pub acts: Entity,
    /// The right column with the list, and the one with the open form.
    pub houses: Entity,
    pub list: Entity,
    pub empty: Entity,
    pub form: Entity,
    pub notice: Entity,
}

pub(super) const LABEL: u8 = 146;
pub(super) const TEXT: u8 = 192;
pub(super) const HEADING: u8 = 247;
pub(super) fn grey(value: u8) -> TextColor {
    TextColor(Color::srgb_u8(value, value, value))
}

pub(super) struct Build<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub skins: &'a Skins,
}
impl Build<'_, '_, '_> {
    pub fn node(&mut self, parent: Entity, node: impl Bundle) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }
    pub fn row(&mut self, parent: Entity, gap: f32) -> Entity {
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
    /// A raised panel; `node` brings its border of 1 px.
    fn raised(&mut self, parent: Entity, node: impl Bundle) -> Entity {
        let light = Color::srgb_u8(116, 117, 117);
        let dark = Color::srgb_u8(20, 20, 20);
        self.commands
            .spawn((
                node,
                BorderColor {
                    top: light,
                    left: light,
                    right: dark,
                    bottom: dark,
                },
                ChildOf(parent),
            ))
            .id()
    }
    pub fn text(&mut self, parent: Entity, value: &str, ink: u8, node: impl Bundle) -> Entity {
        self.commands
            .spawn((
                source::text(value, source::font(self.skins.font.clone(), false)),
                node,
                ChildOf(parent),
            ))
            .try_insert(grey(ink))
            .id()
    }
    /// A label at the left of its value, right-aligned in the given width.
    pub fn label(&mut self, parent: Entity, value: &str, width: f32) {
        let space = self.node(
            parent,
            Node {
                width: px(width),
                flex_shrink: 0.,
                justify_content: JustifyContent::FlexEnd,
                ..default()
            },
        );
        self.text(space, value, LABEL, Node::default());
    }
    pub fn gold(&mut self, parent: Entity) {
        let coin = Picture::Item {
            appearance: 3031,
            count: 1,
        };
        picture(self.commands, self.skins, parent, &coin, 12.);
    }
    pub fn fact(&mut self, parent: Entity, fact: &Fact, width: f32) {
        let row = self.row(parent, 8.);
        self.commands
            .entity(row)
            .entry::<Node>()
            .and_modify(|mut node| node.margin.top = px(2.));
        self.label(row, caption(fact.0), width);
        self.text(row, &fact.1, TEXT, Node::default());
        if fact.2 {
            self.gold(row);
        }
    }
    pub fn button(&mut self, parent: Entity, act: Act, (value, width): (&'static str, f32)) {
        let button = self
            .commands
            .spawn((
                source::button(self.skins.buttons.clone(), width),
                Name::new(format!("cyclopedia.houses.{act:?}")),
                act,
                ChildOf(parent),
            ))
            .observe(pressed)
            .id();
        self.commands.spawn((
            source::button_caption(caption(value), self.skins.font.clone()),
            ChildOf(button),
        ));
    }
    fn above(&mut self, bar: Entity, filter: Filter) -> [Entity; 3] {
        let row = self.row(bar, 5.);
        self.commands
            .entity(row)
            .entry::<Node>()
            .and_modify(|mut node| node.justify_content = JustifyContent::Center);
        let towns = std::iter::once(caption("Own Houses").to_owned())
            .chain(TOWNS.iter().map(|town| town.0.to_owned()))
            .collect();
        let translated =
            |options: &[&'static str]| options.iter().map(|en| caption(en).to_owned()).collect();
        [
            (
                "cyclopedia.houses.town",
                Above::Town,
                towns,
                filter.town,
                215.,
            ),
            (
                "cyclopedia.houses.state",
                Above::State,
                translated(&STATES),
                filter.state,
                214.,
            ),
            (
                "cyclopedia.houses.sort",
                Above::Sort,
                translated(&SORTS),
                filter.sort,
                215.,
            ),
        ]
        .map(|(name, above, options, selected, width)| {
            let entity = combo(self.commands, self.skins, row, options, selected, width);
            self.commands
                .entity(entity)
                .try_insert((Name::new(name), above))
                .observe(filtered);
            entity
        })
    }
}

pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    filter: Filter,
) -> View {
    let shown = frame(
        commands,
        skins,
        "houses",
        generation,
        (Subject::Houses, None),
    );
    commands.entity(shown.overlay).observe(answered);
    let mut build = Build { commands, skins };
    let bar = build.raised(
        shown.body,
        Node {
            border: px(1.).all(),
            width: percent(100.),
            height: px(52.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::new(px(0.), px(0.), px(6.), px(4.)),
            ..default()
        },
    );
    let above = build.above(bar, filter);
    let row = build.row(bar, 20.);
    build
        .commands
        .entity(row)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::Center);
    let kinds = [("Houses and Flats", false), ("Guildhalls", true)].map(|(label, guildhalls)| {
        let radio = check_box(
            build.commands,
            skins,
            row,
            caption(label),
            filter.guildhalls == guildhalls,
        );
        build
            .commands
            .entity(radio)
            .try_insert(Kind { guildhalls })
            .observe(kind_chosen);
        radio
    });

    let columns = build.node(
        shown.body,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            margin: UiRect::top(px(8.)),
            column_gap: px(5.),
            ..default()
        },
    );
    let left = build.raised(
        columns,
        Node {
            border: px(1.).all(),
            width: px(250.),
            height: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            padding: px(7.).all(),
            ..default()
        },
    );
    let map = build
        .commands
        .spawn((
            Name::new("cyclopedia.houses.map"),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(188.),
                height: px(212.),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::BLACK),
            ChildOf(left),
        ))
        .id();
    let card = build.node(
        left,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            overflow: Overflow::clip(),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    // The first button stands at the right edge, the next ones on its left.
    let acts = build.node(
        left,
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::RowReverse,
            flex_wrap: FlexWrap::WrapReverse,
            column_gap: px(5.),
            row_gap: px(3.),
            ..default()
        },
    );
    let right = build.raised(
        columns,
        Node {
            border: px(1.).all(),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_width: px(0.),
            height: percent(100.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let houses = build.node(
        right,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let empty = build.text(
        houses,
        "",
        TEXT,
        Node {
            align_self: AlignSelf::Center,
            margin: UiRect::vertical(px(8.)),
            flex_shrink: 0.,
            ..default()
        },
    );
    let list = list(
        build.commands,
        houses,
        ListSpec {
            cells: Cells::Rows(61.),
            count: 0,
            selected: None,
            remember: None,
        },
    );
    build
        .commands
        .entity(list)
        .try_insert(Name::new("cyclopedia.houses.list"))
        .observe(show::fill)
        .observe(row_chosen);
    let form = build.node(
        right,
        Node {
            display: Display::None,
            width: percent(100.),
            height: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            padding: px(10.).all(),
            ..default()
        },
    );
    let notice = build.text(
        shown.body,
        "",
        TEXT,
        Node {
            display: Display::None,
            flex_shrink: 0.,
            align_self: AlignSelf::Center,
            margin: UiRect::top(px(4.)),
            ..default()
        },
    );
    build
        .commands
        .entity(notice)
        .try_insert(Name::new("cyclopedia.houses.notice"));
    View {
        overlay: shown.overlay,
        above,
        kinds,
        map,
        card,
        acts,
        houses,
        list,
        empty,
        form,
        notice,
    }
}
