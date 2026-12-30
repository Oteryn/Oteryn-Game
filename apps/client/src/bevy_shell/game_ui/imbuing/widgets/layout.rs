use super::*;

fn bevel() -> BorderColor {
    let light = Color::srgb_u8(115, 115, 115);
    let dark = Color::srgb_u8(33, 33, 33);
    BorderColor {
        top: light,
        left: light,
        bottom: dark,
        right: dark,
    }
}

pub(super) fn group(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    id: &'static str,
    title: &str,
    h: f32,
) -> Entity {
    let outer = commands
        .spawn((
            Name::new(id),
            bevel(),
            Node {
                border: px(1.).all(),
                height: px(h),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(outer);
    let header = commands
        .spawn((
            BackgroundColor(Color::srgba_u8(0, 0, 0, 56)),
            Node {
                height: px(16.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .with_child(source::text(title, source::font(skins.font.clone(), false)))
        .id();
    let content = commands
        .spawn(Node {
            flex_grow: 1.,
            min_height: px(0.),
            padding: UiRect {
                left: px(11.),
                right: px(11.),
                top: px(10.),
                bottom: px(11.),
            },
            column_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(outer).add_children(&[header, content]);
    content
}

pub(super) fn blocked(commands: &mut Commands, parent: Entity, height: f32) {
    let panel = commands
        .spawn((
            Name::new("blockedPanels"),
            bevel(),
            BackgroundColor(Color::srgba_u8(0, 0, 0, 68)),
            Node {
                height: px(height),
                flex_shrink: 0.,
                border: px(1.).all(),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(panel);
}

pub(super) fn footer(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    panel: &ImbuePanel,
    control: impl Fn(Kind) -> Control,
) {
    let line = commands
        .spawn((
            Name::new("bottomSep"),
            crate::bevy_shell::local_art::skin::Dress::Groove,
            BackgroundColor(Color::srgb_u8(31, 31, 31)),
            BorderColor::all(Color::srgb_u8(98, 98, 98)),
            Node {
                height: px(2.),
                border: UiRect::bottom(px(1.)),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let bar = commands
        .spawn(Node {
            height: px(20.),
            flex_shrink: 0.,
            column_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(parent).add_children(&[line, bar]);
    // The session reports affordability per offer, never a wallet total.
    let balance = commands
        .spawn((
            Name::new("gold"),
            BackgroundColor(Color::srgba_u8(0, 0, 0, 128)),
            bevel(),
            Node {
                width: px(104.),
                height: px(20.),
                border: px(1.).all(),
                margin: UiRect::right(Val::Auto),
                padding: UiRect::horizontal(px(4.)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::End,
                ..default()
            },
        ))
        .with_child(source::text(
            localized("Gold: —", "Złoto: —"),
            source::font(skins.font.clone(), false),
        ))
        .id();
    pictures::coin(commands, skins, balance);
    commands.entity(bar).add_child(balance);
    let mut add = |kind: Kind, name: &str, width: f32, enabled: bool| {
        let id = commands
            .spawn((source::button(skins.buttons.clone(), width), control(kind)))
            .observe(activate)
            .with_child(source::button_caption(name, skins.font.clone()))
            .id();
        if !enabled {
            commands.entity(id).try_insert(InteractionDisabled);
        }
        commands.entity(bar).add_child(id);
    };
    if panel.selected {
        add(
            Kind::Tracker,
            localized("Imbuement tracker", "Śledzenie nasyceń"),
            132.,
            true,
        );
        if panel.item.is_some() {
            add(
                Kind::Refresh,
                localized("Refresh item", "Odśwież przedmiot"),
                116.,
                !panel.pending,
            );
        }
    }
    add(
        Kind::Close,
        localized("Close", "Zamknij"),
        if polish() { 61. } else { 43. },
        true,
    );
}

// Small, original geometric glyphs. Each run of pixels is a single UI quad.
const ITEM: [&str; 10] = [
    "....##....",
    "....ww....",
    "....ww....",
    "..........",
    "#ww.ww.ww#",
    "#ww.ww.ww#",
    "..........",
    "....ww....",
    "....ww....",
    "....##....",
];
const SCROLL: [&str; 12] = [
    ".########...",
    "#gggggggg#..",
    "#wg######g#.",
    "#ggggggg#gg#",
    ".#gwwwww####",
    ".#gggggg#...",
    "..#ggggaaa#.",
    "..#ggaawwa#.",
    "..#gaawaa#..",
    ".###aaa##...",
    ".#ggga#.....",
    "..####......",
];
fn glyph(commands: &mut Commands, parent: Entity, pixels: &[&str]) {
    let size = pixels.len() as f32;
    for (y, line) in pixels.iter().enumerate() {
        let mut start = 0;
        while start < line.len() {
            let c = line.as_bytes()[start];
            let end = start
                + line.as_bytes()[start..]
                    .iter()
                    .take_while(|&&v| v == c)
                    .count();
            let rgb = match c {
                b'w' => [244, 240, 217],
                b'g' => [199, 166, 107],
                b'a' => [93, 176, 178],
                b'#' => [23, 23, 23],
                _ => {
                    start = end;
                    continue;
                }
            };
            let [r, g, b] = rgb;
            commands.entity(parent).with_child((
                Pickable::IGNORE,
                BackgroundColor(Color::srgb_u8(r, g, b)),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(47. - size + start as f32 * 2.),
                    top: px(23. - size + y as f32 * 2.),
                    width: px((end - start) as f32 * 2.),
                    height: px(2.),
                    ..default()
                },
            ));
            start = end;
        }
    }
}

pub(super) fn picker(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: Control,
    mode: Picker,
    active: bool,
    enabled: bool,
) {
    let (id, caption, pixels) = match mode {
        Picker::Item => ("itemButton", localized("Pick Item", "Przedmiot"), &ITEM[..]),
        Picker::Scroll => (
            "scrollButton",
            localized("Imbue Scroll", "Nasyć zwój"),
            &SCROLL[..],
        ),
    };
    let tile = commands
        .spawn((
            Name::new(id),
            source::button(skins.buttons.clone(), 96.),
            control,
        ))
        .try_insert((
            if active {
                BorderColor::all(Color::srgb_u8(200, 165, 90))
            } else {
                bevel()
            },
            Node {
                width: px(96.),
                height: px(64.),
                border: px(1.).all(),
                flex_shrink: 0.,
                align_items: AlignItems::End,
                justify_content: JustifyContent::Center,
                padding: UiRect::bottom(px(3.)),
                ..default()
            },
        ))
        .observe(activate)
        .with_child(source::text(
            caption,
            source::font(skins.font.clone(), false),
        ))
        .id();
    if !enabled {
        commands.entity(tile).try_insert(InteractionDisabled);
    }
    let drawn = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                ..default()
            },
            ChildOf(tile),
        ))
        .id();
    glyph(commands, drawn, pixels);
    if mode == Picker::Item {
        pictures::crosshair(commands, tile, drawn);
    }
    commands.entity(parent).add_child(tile);
}
