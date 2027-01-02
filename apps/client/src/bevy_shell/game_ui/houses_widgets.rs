use super::*;

fn viewport(commands: &mut Commands, panel: Entity, actions: bool) -> Entity {
    use crate::bevy_shell::game_ui::{hud_panes, otui};
    let frame = commands
        .spawn((
            ChildOf(panel),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_basis: px(0.),
                flex_grow: if actions { 2. } else { 3. },
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let area = commands
        .spawn((
            ChildOf(frame),
            ScrollArea,
            ScrollPosition::default(),
            Node {
                width: percent(100.),
                height: percent(100.),
                min_height: px(0.),
                padding: UiRect::right(px(otui::SCROLL_W + otui::SCROLL_RIGHT + 3.)),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    hud_panes::scroll::spawn(commands, frame, None, area);
    area
}

pub(in crate::bevy_shell::game_ui::feature_dialogs) fn build<const N: usize>(
    commands: &mut Commands,
    skin: &Skins,
    generation: u64,
    fields: &[String; N],
    retained: [Option<Entity>; N],
    model: &Panel,
    message: &str,
) -> Entity {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("houses"),
            GlobalZIndex(165),
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(crate::bevy_shell::game_ui::otui::BOSS_W),
                max_width: percent(96.),
                height: px(crate::bevy_shell::game_ui::otui::BOSS_H),
                max_height: percent(94.),
                overflow: Overflow::clip(),
                padding: UiRect {
                    top: px(34.),
                    bottom: px(10.),
                    left: px(14.),
                    right: px(14.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(panel);
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(commands, skin, panel, generation, Subject::Houses);
    let title = model.page.rows.get(model.index).map_or_else(
        || {
            if polish() {
                "Domy — katalog, aukcje i przekazania".to_owned()
            } else {
                "Houses — Browser, Auctions and Transfers".to_owned()
            }
        },
        |row| {
            let name = if row.name.is_empty() {
                &row.house
            } else {
                &row.name
            };
            if polish() {
                format!("Domy — {name}")
            } else {
                format!("Edit House List — {name}")
            }
        },
    );
    let header = source::dialog_caption(commands, panel, &title, skin.font.clone());
    commands
        .entity(header)
        .entry::<Node>()
        .and_modify(|mut n| n.overflow = Overflow::clip());
    let content = viewport(commands, panel, false);
    label(commands, skin, content, message);
    for (index, prompt) in [
        (0, "World UUID"),
        (1, "Town key"),
        (2, "House row (1 onwards)"),
        (3, "Maximum auction bid / transfer price (gold)"),
        (4, "Enter one character name or UUID per line."),
        (
            5,
            "Door: x y floor / transfer date: YYYY-MM-DD HH:MM:SS UTC",
        ),
        (6, "Type CONFIRM for changes"),
        (7, "Guild access list"),
    ] {
        if index == 7 && !model.guild_acl_selected {
            continue;
        }
        let Some(value) = fields.get(index) else {
            continue;
        };
        label(commands, skin, content, label_for(prompt));
        if index == 4 {
            label(
                commands,
                skin,
                content,
                if polish() {
                    "Wpisz nazwy postaci z tego świata. Usuwanie gracza z domu wymaga UUID. Pusta lista usuwa wszystkich. Przy przekazaniu domu wpisz tu nazwę postaci odbiorcy."
                } else {
                    "Use names from this world. Kick requires a UUID. An empty list removes all members. For transfers, enter the recipient character name here."
                },
            );
        }
        if index == 7 {
            label(
                commands,
                skin,
                content,
                if polish() {
                    "Wpisz po jednej regule @Gildia lub Ranga@Gildia w każdym wierszu. Zapis dostępu gildii zastępuje listy graczy i gildii dla drzwi. Pusta lista usuwa reguły gildii."
                } else {
                    "Enter one @Guild or Rank@Guild selector per line. Save door guilds replaces both the door members and the guild selectors. An empty guild list clears its selectors."
                },
            );
        }
        if let Some(field) = retained[index] {
            commands.entity(content).add_child(field);
            continue;
        }
        let mut editable = EditableText::new(value);
        editable.allow_newlines = matches!(index, 4 | 7);
        editable.max_characters = Some(8192);
        editable.visible_lines = Some(if editable.allow_newlines { 4. } else { 1. });
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                editable,
                TabIndex(index as i32),
                source::font(skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                if matches!(index, 4 | 7) {
                    TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter)
                } else {
                    TextLayout::no_wrap()
                },
                TextCursorStyle::default(),
                Node {
                    width: percent(100.),
                    min_width: px(0.),
                    height: px(if matches!(index, 4 | 7) { 64. } else { 26. }),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    padding: px(4.).all(),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
            ))
            .id();
        commands.entity(content).add_child(field);
    }
    let actions = viewport(commands, panel, true);
    let footer = commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(5.),
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(actions).add_child(footer);
    for (selection, caption) in [
        (Some(0), "Query"),
        (Some(1), "Next"),
        (Some(32), "Guildhalls"),
        (Some(33), "Houses and flats"),
        (Some(34), "All buildings"),
        (Some(35), "Rented"),
        (Some(36), "Auctioned"),
        (Some(37), "All statuses"),
        (Some(38), "Sort by name"),
        (Some(39), "Sort by area"),
        (Some(15), "Sort by auction end"),
        (Some(18), "Catalogue order"),
        (Some(2), "Bid"),
        (Some(10), "Show entrance map"),
        (Some(20), "Owned / incoming"),
        (Some(30), "Previous owned"),
        (Some(29), "Next owned"),
        (Some(21), "Review move-out"),
        (Some(22), "Review cancel move-out"),
        (Some(23), "Review transfer"),
        (Some(24), "Review cancel transfer"),
        (Some(25), "Review accept transfer"),
        (Some(26), "Review reject transfer"),
        (Some(27), "Confirm reviewed action"),
        (Some(28), "Cancel review"),
        (Some(11), "Load guests"),
        (Some(12), "Load subowners"),
        (Some(13), "Load door"),
        (Some(3), "Save guests"),
        (Some(4), "Save subowners"),
        (Some(5), "Save door members"),
        (Some(19), "Save door guilds"),
        (Some(16), "Save guild guests"),
        (Some(17), "Save guild subowners"),
        (None, "Close"),
    ] {
        if matches!(selection, Some(15 | 18)) && !model.auction_order_selected
            || matches!(selection, Some(16 | 17 | 19)) && !model.guild_acl_selected
        {
            continue;
        }
        let button = commands
            .spawn((
                source::button(skin.buttons.clone(), 160.),
                Control {
                    generation,
                    root,
                    selection,
                },
            ))
            .id();
        commands
            .entity(button)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.height = px(26.);
                node.max_width = percent(100.);
                node.overflow = Overflow::clip();
            });
        commands.entity(button).observe(activate);
        let text = commands
            .spawn(source::button_caption(
                label_for(caption),
                skin.font.clone(),
            ))
            .try_insert((
                Node {
                    min_width: px(0.),
                    width: px(150.),
                    flex_shrink: 0.,
                    ..default()
                },
                TextLayout {
                    linebreak: bevy::text::LineBreak::WordOrCharacter,
                    ..TextLayout::justify(Justify::Center)
                },
            ))
            .id();
        commands.entity(button).add_child(text);
        commands
            .entity(if selection.is_some() { footer } else { panel })
            .add_child(button);
    }
    root
}
