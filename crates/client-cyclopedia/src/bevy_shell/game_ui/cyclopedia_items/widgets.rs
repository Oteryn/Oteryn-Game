//! The areas of `tab/items/items.otui` in the body of the Cyclopedia window.
use super::{
    super::{
        cyclopedia_frame::frame,
        cyclopedia_navigation::Subject,
        parts::{Cells, ListSpec, SearchSpec, check_box, combo, list, scrollbar, search},
    },
    show::CLASSES,
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{text::EditableTextFilter, ui_widgets::ScrollArea};
use std::time::Duration;

/// The widgets the tab changes while it is open.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub overlay: Entity,
    pub categories: Entity,
    pub level: Entity,
    pub vocation: Entity,
    pub one_hand: Entity,
    pub two_hands: Entity,
    pub class: Entity,
    pub items: Entity,
    pub picture: Entity,
    pub search: Entity,
    pub notice: Entity,
    pub source: Entity,
    pub npc: Entity,
    pub average: Entity,
    pub manage: Entity,
    pub empty: Entity,
    pub info: Entity,
    pub details: Entity,
    pub sell: Entity,
    pub buy: Entity,
    pub market: Entity,
    pub own: Entity,
    pub result: Entity,
    pub track: Entity,
    pub sale: Entity,
    pub loot: Entity,
}

/// OTClient's left column.
const LEFT: f32 = 200.;
const GAP: f32 = 5.;

struct Build<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    skins: &'a Skins,
}
impl Build<'_, '_, '_> {
    fn node(&mut self, parent: Entity, node: impl Bundle) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }
    fn row(&mut self, parent: Entity) -> Entity {
        self.node(
            parent,
            sheet::styled(
                "cyclopedia.items.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    column_gap: px(GAP),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        )
    }
    /// Space above a part, besides the gap of its column.
    fn above(&mut self, part: Entity, space: f32) {
        self.commands
            .entity(part)
            .entry::<Node>()
            .and_modify(move |mut node| node.margin.top = px(space));
    }
    fn column(&mut self, parent: Entity, height: f32) -> Entity {
        self.node(
            parent,
            sheet::styled(
                "cyclopedia.items.column",
                Node {
                    width: percent(100.),
                    height: px(height),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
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
    fn button(&mut self, parent: Entity, value: &str, width: f32) -> Entity {
        let button = self
            .commands
            .spawn((
                source::button(self.skins.buttons.clone(), width),
                ChildOf(parent),
            ))
            .id();
        self.commands.spawn((
            source::button_caption(value, self.skins.font.clone()),
            ChildOf(button),
        ));
        button
    }
    fn toggle(&mut self, parent: Entity, value: &str, toggle: Toggle) -> Entity {
        let button = self.button(parent, value, 47.);
        self.commands
            .entity(button)
            .try_insert(toggle)
            .observe(toggled);
        button
    }
    fn check(&mut self, parent: Entity, value: &str, check: Check) -> Entity {
        let row = check_box(self.commands, self.skins, parent, value, false);
        self.commands.entity(row).try_insert(check).observe(checked);
        row
    }
    /// A sunken field whose text scrolls.
    fn area(&mut self, parent: Entity) -> Entity {
        let frame = self
            .commands
            .spawn((
                sheet::styled(
                    "cyclopedia.items.text",
                    Node {
                        width: percent(100.),
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_height: px(0.),
                        ..default()
                    },
                ),
                sheet::background("cyclopedia.items.text"),
                BorderColor {
                    top: Color::srgb_u8(20, 20, 20),
                    left: Color::srgb_u8(20, 20, 20),
                    right: Color::srgb_u8(116, 117, 117),
                    bottom: Color::srgb_u8(116, 117, 117),
                },
                ChildOf(parent),
            ))
            .id();
        let area = self
            .commands
            .spawn((
                ScrollArea,
                ScrollPosition::default(),
                sheet::styled(
                    "cyclopedia.items.scroll",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        height: percent(100.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                ChildOf(frame),
            ))
            .id();
        scrollbar(self.commands, frame, area);
        area
    }
    /// The gold value at the right end of a row.
    fn value(&mut self, parent: Entity, label: &str) -> Entity {
        let row = self.row(parent);
        self.text(row, label);
        self.node(
            row,
            sheet::styled(
                "cyclopedia.items.space",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
        );
        let field = self
            .commands
            .spawn((
                sheet::styled(
                    "cyclopedia.items.value",
                    Node {
                        flex_shrink: 0.,
                        justify_content: JustifyContent::FlexEnd,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                source::frame(self.skins.inset.clone(), [1.; 4]),
                ChildOf(row),
            ))
            .id();
        let text = self.text(field, "0");
        picture(
            self.commands,
            self.skins,
            field,
            &Picture::Item {
                appearance: 3031,
                count: 1,
            },
            14.,
        );
        text
    }
}

pub(super) fn build(commands: &mut Commands, skins: &Skins, generation: u64) -> View {
    let shown = frame(
        commands,
        skins,
        "cyclopedia_items",
        generation,
        (Subject::Items, None),
    );
    let mut build = Build { commands, skins };
    let body = build.node(
        shown.body,
        sheet::styled(
            "cyclopedia.items.body",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                ..default()
            },
        ),
    );
    let left = build.node(
        body,
        sheet::styled(
            "cyclopedia.items.left",
            Node {
                width: px(LEFT),
                height: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(GAP),
                ..default()
            },
        ),
    );
    build.commands.spawn((
        sheet::styled(
            "cyclopedia.items.separator",
            Node {
                height: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
        BorderColor {
            left: Color::srgb_u8(27, 27, 27),
            right: Color::srgb_u8(116, 116, 116),
            ..BorderColor::all(Color::NONE)
        },
        ChildOf(body),
    ));
    let right = build.node(
        body,
        sheet::styled(
            "cyclopedia.items.right",
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                height: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );

    build.text(left, &format!("{}:", caption("Categories")));
    let area = build.column(left, 60.);
    let categories = list(
        build.commands,
        area,
        ListSpec {
            cells: Cells::Rows(16.),
            count: 0,
            selected: None,
            remember: None,
        },
    );
    build
        .commands
        .entity(categories)
        .try_insert(Name::new("cyclopedia.items.categories"))
        .observe(fill_category)
        .observe(category_chosen);
    let row = build.row(left);
    build.above(row, 25.);
    let level = build.toggle(row, caption("Level"), Toggle::Level);
    let vocation = build.toggle(row, caption("Voc."), Toggle::Vocation);
    let one_hand = build.toggle(row, "1H", Toggle::OneHand);
    let two_hands = build.toggle(row, "2H", Toggle::TwoHands);
    let row = build.row(left);
    let class = combo(
        build.commands,
        skins,
        row,
        CLASSES.map(|class| caption(class).to_owned()).into(),
        0,
        77.,
    );
    build.commands.entity(class).observe(class_chosen);
    let label = build.text(left, &format!("{}:", caption("Items")));
    build.above(label, 5.);
    // The list gives way to a long notice and the choice of the value's source.
    let area = build.node(
        left,
        sheet::styled(
            "cyclopedia.items.choice",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let items = list(
        build.commands,
        area,
        ListSpec {
            cells: Cells::Rows(35.),
            count: 0,
            selected: None,
            remember: None,
        },
    );
    build
        .commands
        .entity(items)
        .try_insert(Name::new("cyclopedia.items.list"))
        .observe(fill_item)
        .observe(item_chosen);
    let row = build.row(left);
    let slot = build
        .commands
        .spawn((
            sheet::styled(
                "cyclopedia.items.picture",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            crate::bevy_shell::local_art::skin::slot_frame(&skins.inset),
            ChildOf(row),
        ))
        .id();
    let drawn = picture(build.commands, skins, slot, &Picture::Unknown, 32.);
    let side = build.node(
        row,
        sheet::styled(
            "cyclopedia.items.side",
            Node {
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    build.text(side, &format!("{}:", caption("Search")));
    let line = build.row(side);
    let field = search(
        build.commands,
        skins,
        line,
        SearchSpec {
            text: "",
            width: px(134.),
            max: 64,
            rest: Duration::from_millis(350),
            clear: false,
        },
    );
    build
        .commands
        .entity(field)
        .try_insert(Name::new("cyclopedia.items.search"))
        .observe(searched);
    let clear = build.button(line, "X", 20.);
    build
        .commands
        .entity(clear)
        .try_insert(Name::new("cyclopedia.items.clear"))
        .observe(cleared);
    let notice = build.text(left, "");
    build.commands.entity(notice).try_insert((
        TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter),
        sheet::styled(
            "cyclopedia.items.notice",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
    let source_area = build.node(
        left,
        sheet::styled(
            "cyclopedia.items.source",
            Node {
                display: Display::None,
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    build.text(source_area, &format!("{}:", caption("Loot Value Source")));
    let npc = build.check(source_area, caption("NPC Buy Value"), Check::Npc);
    let average = build.check(source_area, caption("Market Average Value"), Check::Market);
    let manage = build.button(shown.footer, caption("Manage Containers"), 128.);
    build.commands.entity(manage).observe(manage_containers);

    let empty = build.text(
        right,
        caption("Please select an item from the list to see its details here."),
    );
    let info = build.node(
        right,
        sheet::styled(
            "cyclopedia.items.info",
            Node {
                display: Display::None,
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    build.text(info, &format!("{}:", caption("Basic Item Details")));
    let area = build.column(info, 140.);
    let details = build.area(area);
    build
        .commands
        .entity(details)
        .try_insert(Name::new("cyclopedia.items.details"));
    let row = build.node(
        info,
        sheet::styled(
            "cyclopedia.items.trade",
            Node {
                width: percent(100.),
                height: px(100. + 17.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let [sell, buy] = ["Sell To", "Buy From"].map(|title| {
        let column = build.node(
            row,
            sheet::styled(
                "cyclopedia.items.trader",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    height: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        );
        build.text(column, &format!("{}:", caption(title)));
        let area = build.area(column);
        let text = build.text(area, "");
        build.commands.entity(text).try_insert((
            TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter),
            sheet::styled(
                "cyclopedia.items.prices",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ));
        text
    });
    let market = build.value(info, &format!("{}:", caption("Average Market Value")));
    let row = build.row(info);
    build.text(row, &format!("{}:", caption("Own Value")));
    build.node(
        row,
        sheet::styled(
            "cyclopedia.items.space",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
    );
    let own = search(
        build.commands,
        skins,
        row,
        SearchSpec {
            text: "",
            width: px(100.),
            max: 9,
            rest: Duration::ZERO,
            clear: false,
        },
    );
    build
        .commands
        .entity(own)
        .try_insert((
            Name::new("cyclopedia.items.own"),
            EditableTextFilter::new(|letter| letter.is_ascii_digit()),
            TextLayout {
                justify: Justify::Right,
                linebreak: bevy::text::LineBreak::NoWrap,
            },
        ))
        .observe(valued);
    let result = build.value(info, &format!("{}:", caption("Resulting Value")));
    build
        .commands
        .entity(result)
        .try_insert(Name::new("cyclopedia.items.result"));
    build.node(
        info,
        sheet::styled(
            "cyclopedia.items.space",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
    );
    let foot = build.row(info);
    let side = build.node(
        foot,
        sheet::styled(
            "cyclopedia.items.skips",
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                ..default()
            },
        ),
    );
    let track = build.check(side, caption("Track drops of this item"), Check::Track);
    let sale = build.check(side, caption("Skip when Quick Selling"), Check::Sale);
    let loot = build.check(foot, caption("Skip when Quick Looting"), Check::Loot);
    View {
        overlay: shown.overlay,
        categories,
        level,
        vocation,
        one_hand,
        two_hands,
        class,
        items,
        picture: drawn,
        search: field,
        notice,
        source: source_area,
        npc,
        average,
        manage,
        empty,
        info,
        details,
        sell,
        buy,
        market,
        own,
        result,
        track,
        sale,
        loot,
    }
}
