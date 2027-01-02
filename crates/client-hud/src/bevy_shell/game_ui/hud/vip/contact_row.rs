use super::*;
use crate::bevy_shell::ui::{sheet, window_tree};
pub(super) fn spawn(
    commands: &mut Commands,
    (skins, tree): (&Skins, &window_tree::Item),
    list: Entity,
    (generation, revision): (u64, u64),
    entry: &Contact,
    group: Option<u8>,
    add_description: bool,
) {
    let built = window_tree::build(commands, skins, tree);
    let row = built.root;
    commands
        .entity(row)
        .try_insert((
            Row {
                group,
                generation,
                entry: entry.entry,
            },
            Control {
                generation,
                revision,
                command: Action::Edit(entry.entry),
            },
            Pickable::default(),
            Hovered::default(),
            TabIndex(0),
            crate::bevy_shell::primary_button::KeyActivated,
        ))
        .observe(input::activate)
        .observe(row_click);
    let glyph = commands
        .spawn((
            VipMetadata {
                generation,
                entry: entry.entry,
                description: false,
            },
            Name::new(format!("vip.icon.{}", entry.entry)),
            source::text(
                vip_icon_text(entry.icon),
                source::font(skins.font.clone(), false),
            ),
            // Text alternative of the artwork icon; the ImageNode below is what is drawn.
            sheet::styled_as(
                "vip.icon.text",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .id();
    if add_description {
        commands.spawn((
            VipMetadata {
                generation,
                entry: entry.entry,
                description: true,
            },
            Name::new(format!("vip.description.{}", entry.entry)),
            source::text(
                entry.description.as_deref().unwrap_or(""),
                source::font(skins.font.clone(), false),
            ),
            sheet::styled_as(
                "vip.description",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            sheet::background("vip.description"),
            GlobalZIndex(280),
        ));
    }
    commands
        .entity(built.slot("name").entity)
        .try_insert((
            VipNameLabel {
                group,
                generation,
                entry: entry.entry,
            },
            Text::new(&entry.name),
            TextLayout::linebreak(bevy::text::LineBreak::NoWrap),
        ))
        .entry::<Node>()
        .and_modify(|mut node| node.overflow = Overflow::clip_x());
    commands.entity(built.slot("icon").entity).try_insert((
        presentation::Icon(entry.entry),
        ImageNode::default(),
        Pickable::IGNORE,
    ));
    let context = button(
        commands,
        skins,
        Control {
            generation,
            revision,
            command: Action::Context(entry.entry),
        },
        "…",
        18.,
        "vip.context",
    );
    // Retain the keyboard-accessible action as a compact alternative to right-click.
    commands
        .entity(context)
        .observe(menu::below_button)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.height = px(16.);
            node.min_height = px(16.);
            node.flex_shrink = 0.;
            node.padding = UiRect::all(px(0.));
        });
    built.put(commands, "icon_text", &[glyph]);
    built.put(commands, "menu", &[context]);
    commands.entity(list).add_child(row);
}
