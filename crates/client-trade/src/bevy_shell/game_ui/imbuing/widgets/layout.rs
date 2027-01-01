use super::*;
use crate::bevy_shell::game_ui::shared::thousands;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::imbuement_details::Material;

/// The height of the window before an item is chosen.
pub(super) const EMPTY: f32 = 392.;
/// What the window has above and below its page: the edges, the line and the footer.
pub(super) const AROUND: f32 = 87.;

pub(super) fn tier_name(tier: u8) -> String {
    match tier {
        1 => localized("Basic", "Podstawowe").to_owned(),
        2 => localized("Intricate", "Złożone").to_owned(),
        3 => localized("Powerful", "Potężne").to_owned(),
        _ => shrine_format!("Tier {tier}", "Poziom {tier}"),
    }
}

/// The name of the chosen item at the left of its picture.
pub(super) fn chosen_item(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    item: &ItemEntry,
) {
    let label = item_label(item, "");
    let name = commands
        .spawn((
            sheet::styled(
                "imbuing.chosen.name",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    justify_content: JustifyContent::FlexEnd,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let name_text = commands
        .spawn(source::text(
            label.strip_suffix(" × 1").unwrap_or(&label),
            source::font(skins.font.clone(), false),
        ))
        .try_insert((
            TextLayout::default(),
            sheet::styled("imbuing.chosen.label", Node::default()),
        ))
        .id();
    commands.entity(name).add_child(name_text);
    let place = commands
        .spawn((
            sheet::styled(
                "imbuing.chosen.picture",
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    if let Some(picture) = item_picture(commands, place, item) {
        enlarge(commands, picture);
    }
}

fn enlarge(commands: &mut Commands, picture: Entity) {
    commands
        .entity(picture)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.width = px(64.);
            node.height = px(64.);
        });
}

/// A count or a price that the player cannot meet.
const MISSING: Color = Color::srgb_u8(0xc0, 0x40, 0x40);

/// A dark field with one number, and what it means under the pointer.
fn field(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    width: f32,
    (value, short): (&str, bool),
    hover: String,
) -> Entity {
    let mut text = commands.spawn(source::text(value, source::font(skins.font.clone(), false)));
    if short {
        text.try_insert(TextColor(MISSING));
    }
    let text = text.id();
    commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            HoverText(hover),
            sheet::styled(
                "imbuing.field",
                Node {
                    width: px(width),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .add_child(text)
        .id()
}

/// The price of an action below its button.
pub(super) fn price(
    commands: &mut Commands,
    skins: &Skins,
    column: Entity,
    (gold, short): (u64, bool),
    hover: String,
) {
    let place = field(
        commands,
        skins,
        column,
        128.,
        (&thousands(gold), short),
        hover,
    );
    pictures::coin(commands, skins, place);
}

/// The place of one action: the button is added next and its price below it.
pub(super) fn action(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "imbuing.action",
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}

/// A material: its picture and below it how many of them the player has and the imbuement
/// takes.
pub(super) fn material(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    wanted: &Material,
    have: Option<u64>,
) {
    let name = material_name(&wanted.definition_key);
    let hover = format!("{} × {name}", wanted.quantity);
    let column = action(commands, parent);
    let tile = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            HoverText(hover.clone()),
            sheet::styled(
                "imbuing.material",
                Node {
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            ChildOf(column),
        ))
        .id();
    let appearance = crate::play::PlayLink::key_definition(&wanted.definition_key)
        .and_then(crate::play::PlayLink::definition_appearance);
    if let Some(appearance) = appearance {
        let picture = item_facts::picture(commands, tile, appearance, 1, false);
        enlarge(commands, picture);
    } else {
        text(commands, skins, tile, name);
    }
    let need = wanted.quantity;
    let count = have.map_or_else(|| need.to_string(), |have| format!("{have}/{need}"));
    let hover = if have.is_some() {
        shrine_format!(
            "{hover}\nCounted in the main backpack and its open bags.",
            "{hover}\nPoliczono w głównym plecaku i w otwartych torbach."
        )
    } else {
        hover
    };
    let short = have.is_some_and(|have| have < u64::from(need));
    field(commands, skins, column, 66., (&count, short), hover);
}

/// The caption of the lower part.
pub(super) fn purpose(panel: &ImbuePanel, selection: &Selection) -> String {
    if let Some(active) = selection.active(panel) {
        let name = family_name(active.family);
        return shrine_format!("Clear Imbuement \"{name}\"", "Usunięcie nasycenia „{name}”");
    }
    let empty = |window: &&oteryn_client_ui::imbue::imbuement::ImbuementWindow| {
        window
            .applied
            .iter()
            .all(|applied| applied.slot != panel.slot)
    };
    let chosen = selection.offer.filter(|offer| *offer == panel.offer);
    match panel
        .window
        .as_ref()
        .filter(empty)
        .zip(chosen)
        .and_then(|(window, offer)| window.offers.get(offer))
    {
        Some(offer) => shrine_format!(
            "Imbue Empty Slot with \"{} {}\"",
            "Nasycenie pustego gniazda: „{} {}”",
            tier_name(offer.tier),
            family_name(offer.family)
        ),
        None => localized("Requirements and cost", "Wymagania i koszt").to_owned(),
    }
}

/// The imbuement in the chosen slot, in the place of the ones to choose from.
pub(super) fn applied(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    active: &AppliedImbuement,
) {
    let content = group(
        commands,
        skins,
        parent,
        "clearImbuementPanel",
        localized("Active Imbuement", "Nałożone nasycenie"),
        161.,
        [11., 6.],
    );
    if let Some(picture) = pictures::imbuement(active.family, active.tier) {
        super::super::super::parts::exact(commands, skins, content, picture);
    }
    let name = format!("{} {}", tier_name(active.tier), family_name(active.family));
    let words = column(commands, content, 10);
    text(commands, skins, words, &name);
    text(
        commands,
        skins,
        words,
        &effects::description(active.family, active.tier),
    );
}

/// How long the imbuement still lasts, of the twenty hours it starts with.
pub(super) fn time_left(commands: &mut Commands, skins: &Skins, parent: Entity, remaining_ms: u64) {
    const WHOLE_MS: u64 = 72_000_000;
    let minutes = remaining_ms / 60_000;
    let place = action(commands, parent);
    commands
        .entity(place)
        .try_insert(HoverText(
            localized(
                "Shows how long the imbuement is still active.",
                "Pokazuje, jak długo nasycenie jeszcze działa.",
            )
            .into(),
        ))
        .entry::<Node>()
        .and_modify(|mut node| node.width = px(240.));
    super::super::super::parts::progress(
        commands,
        skins,
        place,
        (remaining_ms.min(WHOLE_MS), WHOLE_MS),
        &format!("{}h {}min", minutes / 60, minutes % 60),
        Color::srgb_u8(0, 150, 0),
    );
}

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
    [side, top]: [f32; 2],
) -> Entity {
    let outer = commands
        .spawn((
            bevel(),
            sheet::styled(
                id,
                Node {
                    border: px(1.).all(),
                    height: px(h),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(outer);
    let header = commands
        .spawn((
            sheet::background("imbuing.group.title"),
            sheet::styled(
                "imbuing.group.title",
                Node {
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .with_child(source::text(title, source::font(skins.font.clone(), false)))
        .id();
    let content = commands
        .spawn(sheet::styled(
            "imbuing.group.content",
            Node {
                flex_grow: 1.,
                min_height: px(0.),
                padding: UiRect {
                    left: px(side),
                    right: px(side),
                    top: px(top),
                    bottom: px(4.),
                },
                ..default()
            },
        ))
        .id();
    commands.entity(outer).add_children(&[header, content]);
    content
}

pub(super) fn blocked(commands: &mut Commands, parent: Entity, height: f32) {
    let panel = commands
        .spawn((
            bevel(),
            sheet::background("blockedPanels"),
            sheet::styled(
                "blockedPanels",
                Node {
                    height: px(height),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(panel);
}

pub(super) fn footer(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (panel, carried): (&ImbuePanel, Option<&carried::Carried>),
    control: impl Fn(Kind) -> Control,
) -> Entity {
    let line = commands
        .spawn((
            crate::bevy_shell::local_art::skin::Dress::Groove,
            sheet::background("bottomSep"),
            sheet::border_color("bottomSep"),
            sheet::styled(
                "bottomSep",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    let bar = commands
        .spawn(sheet::styled(
            "imbuing.footer",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_children(&[line, bar]);
    // The session sends no total: this is the gold that the client sees carried.
    let balance = commands
        .spawn((
            sheet::background("gold"),
            bevel(),
            sheet::styled(
                "gold",
                Node {
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::End,
                    ..default()
                },
            ),
        ))
        .with_child(source::text(
            carried.map_or_else(
                || localized("Gold: —", "Złoto: —").to_owned(),
                |carried| thousands(carried.gold()),
            ),
            source::font(skins.font.clone(), false),
        ))
        .id();
    if carried.is_some() {
        commands.entity(balance).try_insert(HoverText(
            localized(
                "Gold in the main backpack and its open bags",
                "Złoto w głównym plecaku i w otwartych torbach",
            )
            .into(),
        ));
    }
    pictures::coin(commands, skins, balance);
    commands.entity(bar).add_child(balance);
    // What the last action came to, between the balance and the buttons.
    let status = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "imbuing.status",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            ChildOf(bar),
        ))
        .id();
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
    status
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
                sheet::styled(
                    "imbuing.glyph.dot",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(47. - size + start as f32 * 2.),
                        top: px(23. - size + y as f32 * 2.),
                        width: px((end - start) as f32 * 2.),
                        ..default()
                    },
                ),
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
            sheet::styled(
                id,
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::End,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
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
            sheet::styled(
                "imbuing.tile.glyph",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
            ChildOf(tile),
        ))
        .id();
    glyph(commands, drawn, pixels);
    if mode == Picker::Item {
        pictures::crosshair(commands, tile, drawn);
    }
    commands.entity(parent).add_child(tile);
}
