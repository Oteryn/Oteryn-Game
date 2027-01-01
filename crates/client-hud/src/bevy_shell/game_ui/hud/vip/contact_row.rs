use super::*;
use crate::bevy_shell::ui::sheet;
pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    list: Entity,
    (generation, revision): (u64, u64),
    entry: &Contact,
    group: Option<u8>,
    add_description: bool,
) {
    let row = commands
        .spawn((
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
            sheet::styled(
                "vip.entry",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .observe(input::activate)
        .observe(row_click)
        .id();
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
    let mut font = source::font(skins.font.clone(), false);
    font.font_size = bevy::text::FontSize::Px(11.);
    let name = commands
        .spawn((
            VipNameLabel {
                group,
                generation,
                entry: entry.entry,
            },
            source::text(&entry.name, font),
            sheet::styled(
                "vip.name",
                Node {
                    flex_grow: 1.,
                    overflow: Overflow::clip_x(),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(name)
        .try_insert(TextLayout::linebreak(bevy::text::LineBreak::NoWrap));
    let icon = commands
        .spawn((
            presentation::Icon(entry.entry),
            ImageNode::default(),
            sheet::styled(
                "vip.icon",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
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
    commands
        .entity(row)
        .add_children(&[icon, glyph, name, context]);
    commands.entity(list).add_child(row);
}
