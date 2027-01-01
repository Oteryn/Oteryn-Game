use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::ui_widgets::ScrollArea;
mod blocks;
mod help;
mod hud;
mod layout;
#[cfg(test)]
mod layout_tests;
mod polish;
mod rows;
pub(super) use layout::block;
pub use polish::caption as localized;

pub fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    assets: Res<AssetServer>,
    state: Res<OptionsState>,
) {
    let check_skins = CheckSkins {
        checked: assets.load("images/skin/classic/checkbox-checked.png"),
        unchecked: assets.load("images/skin/classic/checkbox-unchecked.png"),
    };
    let modal = commands
        .spawn((
            OptionsDialog,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("options_dialog"),
            GlobalZIndex(100),
            sheet::styled(
                "options.dialog",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    display: Display::None,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    // OptionsMenuDialog.qml: width685, pagepreferredheight470, leftcontent115+2*(2+5).
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            TabGroup {
                order: 1,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "options.panel",
                Node {
                    max_width: percent(98.),
                    max_height: percent(98.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(modal).add_child(panel);
    source::dialog_caption(
        &mut commands,
        panel,
        localized("Options"),
        skins.font.clone(),
    );
    let body = commands
        .spawn(sheet::styled(
            "options.body",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                ..default()
            },
        ))
        .id();
    let nav = commands
        .spawn((
            ScrollArea,
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "options.navigation.frame",
                Node {
                    flex_shrink: 0.,
                    height: percent(100.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    let navigation = commands
        .spawn((
            Navigation,
            sheet::styled(
                "options.navigation",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(nav).add_child(navigation);
    let right = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "options.page_frame",
                Node {
                    height: percent(100.),
                    flex_grow: 1.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    let page = commands
        .spawn((
            PageBody,
            ScrollArea,
            sheet::styled(
                "options.page",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    let reset_row = commands
        .spawn(sheet::styled(
            "options.reset_row",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::End,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let reset = button(
        &mut commands,
        &skins,
        localized("Reset"),
        footer_width(localized("Reset")),
        Control::Reset,
        "options.reset",
    );
    commands.entity(reset_row).add_child(reset);
    commands.entity(right).add_children(&[page, reset_row]);
    commands.entity(body).add_children(&[nav, right]);
    let feedback = commands
        .spawn((
            Feedback,
            source::text("", source::font(skins.font.clone(), true)),
            // `project` opens the line for a text. A minimum height would be its measured height.
            sheet::styled(
                "options.feedback",
                Node {
                    width: percent(100.),
                    height: px(0.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    let footer = commands
        .spawn(sheet::styled(
            "options.footer",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let advanced = checkbox(
        &mut commands,
        &skins,
        &check_skins,
        (localized("Show Advanced Options"), "options.advanced"),
        Control::Advanced,
        true,
        state.advanced,
    );
    let label = localized("Show Advanced Options").chars().count() as f32;
    let mut node = source::checkbox_row(true);
    node.width = px((26. + 6.65 * label).ceil());
    node.margin.right = Val::Auto;
    commands.entity(advanced).try_insert(node);
    commands.entity(footer).add_child(advanced);
    for (caption, control, id) in [
        ("OK", Control::Ok, "options.ok"),
        ("Apply", Control::Apply, "options.apply"),
        ("Cancel", Control::Cancel, "options.cancel"),
    ] {
        let entity = button(
            &mut commands,
            &skins,
            localized(caption),
            footer_width(localized(caption)),
            control,
            id,
        );
        commands.entity(footer).add_child(entity);
    }
    let line = commands
        .spawn((
            sheet::styled(
                "options.footer.line",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.13, 0.13, 0.13)),
            crate::bevy_shell::local_art::skin::Dress::Groove,
        ))
        .id();
    commands
        .entity(panel)
        .add_children(&[body, feedback, line, footer]);
    commands.insert_resource(check_skins);
}
/// The buttons below the page are 43 pixels wide; a longer translation takes more.
fn footer_width(caption: &str) -> f32 {
    if caption.chars().count() > 6 {
        66.
    } else {
        43.
    }
}
/// The original icon of a category. The other pages have none.
const fn icon_key(page: Page) -> Option<&'static str> {
    Some(match page {
        Page::Basic => "options-basic",
        Page::Controls => "options-controls",
        Page::Interface => "options-interface",
        Page::Graphics => "options-graphics",
        Page::Sound => "options-sound",
        Page::Misc => "options-misc",
        Page::Help => "options-help",
        _ => return None,
    })
}
fn icon(commands: &mut Commands, skins: &Skins, parent: Entity, page: Page) {
    let Some(key) = icon_key(page) else { return };
    // The caption says the same, so a missing picture needs no text in its place.
    let icon = crate::bevy_shell::game_ui::art::styled(
        commands,
        &skins.font,
        key,
        "",
        "options.navigation.icon",
    );
    commands
        .entity(icon)
        .try_insert((Pickable::IGNORE, ChildOf(parent)));
}
/// One accordion category: its own button, and its other pages only while one of them is open.
/// The open page has a right arrow, a closed category with more pages a down arrow.
pub(super) fn category(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    pages: &[Page],
    current: Page,
    advanced: bool,
) {
    let expanded = pages.contains(&current);
    let shown = if expanded { pages.len() } else { 1 };
    let [dark, light] = [23, 119].map(|grey| Color::srgb_u8(grey, grey, grey));
    let group = commands
        .spawn((
            source::navigation_group(shown),
            BorderColor {
                top: dark,
                left: dark,
                bottom: light,
                right: light,
            },
        ))
        .id();
    commands.entity(parent).add_child(group);
    for &page in pages.iter().take(shown) {
        let entity = button(
            commands,
            skins,
            localized(page.label(advanced)),
            113.,
            Control::Page(page),
            &format!("options.page.{page:?}"),
        );
        if pages.first() == Some(&page) {
            icon(commands, skins, entity, page);
        }
        let arrow = if page == current {
            commands.entity(entity).try_insert(bevy::ui::Checked);
            Some("►")
        } else {
            (!expanded && pages.len() > 1).then_some("▼")
        };
        if let Some(arrow) = arrow {
            crate::bevy_shell::game_ui::parts::arrow(commands, entity, page == current);
            let mark = commands
                .spawn((
                    source::text(arrow, source::font(skins.font.clone(), false)),
                    Visibility::Hidden,
                    sheet::styled(
                        "options.navigation.arrow",
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                    ),
                ))
                .id();
            commands.entity(entity).add_child(mark);
        }
        commands.entity(group).add_child(entity);
    }
}
pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    label: &str,
    width: f32,
    control: Control,
    id: &str,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            control,
            Name::new(id.to_owned()),
        ))
        .observe(activate)
        .id();
    let text = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    entity
}
fn checkbox(
    commands: &mut Commands,
    skins: &Skins,
    checks: &CheckSkins,
    label: (&str, &str),
    control: Control,
    framed: bool,
    checked: bool,
) -> Entity {
    let (label, id) = label;
    let mut node = source::checkbox_row(framed);
    if framed {
        node.width = percent(100.);
    } else {
        // The footer label owns the space before its fixed-width action buttons.
        node.min_width = px(0.);
        node.flex_grow = 1.;
        node.flex_shrink = 1.;
        node.flex_basis = px(0.);
    }
    let entity = commands
        .spawn((source::checkbox(node), control, Name::new(id.to_owned())))
        .observe(toggle)
        .id();
    if framed {
        commands
            .entity(entity)
            .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    }
    if checked {
        commands.entity(entity).try_insert(bevy::ui::Checked);
    }
    let indicator = commands
        .spawn((
            source::checkbox_indicator(if checked {
                checks.checked.clone()
            } else {
                checks.unchecked.clone()
            }),
            Indicator(entity),
        ))
        .id();
    let text = commands
        .spawn(source::text(label, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "options.check.caption",
                Node {
                    // Fill the row after the indicator instead of using min-content width.
                    flex_grow: 1.,
                    flex_shrink: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(entity).add_children(&[indicator, text]);
    entity
}
/// The page, the picked key binding, the search text, the help topic and the preset to remove.
pub type Shown<'a> = (
    Page,
    Option<&'static str>,
    &'a str,
    Option<&'a (crate::play::help::Topic, String)>,
    Option<&'a str>,
);
pub fn page(
    commands: &mut Commands,
    parent: Entity,
    (page, binding, search, help, removing): Shown<'_>,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &crate::play::ReferencePreferences,
) {
    if matches!(page, Page::Sound | Page::BattleSounds | Page::UiSounds) {
        let status = commands
            .spawn((
                audio_feedback::Status,
                source::text("", source::font(skins.font.clone(), true)),
                sheet::styled(
                    "options.sound.status",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        display: Display::None,
                        ..default()
                    },
                ),
            ))
            .try_insert(TextLayout::default())
            .id();
        commands.entity(parent).add_child(status);
    }
    if page == Page::Sound {
        super::audio_device::build(commands, parent, skins, draft);
    }
    if page == Page::Hud {
        return hud::build(commands, parent, skins, checks, draft);
    }
    if page == Page::Help {
        super::guide::build(commands, parent, skins, help);
        super::transfer::build(commands, parent, skins);
        super::minimap_transfer::build(commands, parent, skins);
    }
    if page == Page::Shortcuts {
        super::shortcuts::build(commands, parent, skins, draft, binding);
    }
    if page == Page::Diagnostics {
        crate::bevy_shell::diagnostics::options_section(commands, parent, skins);
    }
    if page.edits_hotkey_set() {
        super::profiles::build(commands, parent, skins, draft, removing);
    }
    if page.lists_bindings() {
        let action_bar = page == Page::ActionBarHotkeys;
        super::keys::build(
            commands,
            parent,
            skins,
            draft,
            (action_bar, binding),
            search,
        );
    }
    if page == Page::CustomHotkeys {
        super::super::hotkeys::build(commands, parent, skins);
    }
    layout::build(commands, parent, skins, checks, draft, page);
    match page {
        Page::Interface => {
            super::theme::choices(commands, parent, skins, draft.miscellaneous.interface_theme);
            super::language::build(commands, parent, skins, draft);
        }
        Page::Screenshots => super::screenshots::build(commands, parent, skins, draft),
        _ => {}
    }
}

fn spawn_row(
    commands: &mut Commands,
    skins: &Skins,
    checks: &CheckSkins,
    row: &metadata::Row,
    draft: &crate::play::ReferencePreferences,
    look: rows::Look,
) -> Entity {
    let entity = match row.editor {
        Editor::Check { .. } => {
            let entity = checkbox(
                commands,
                skins,
                checks,
                (localized(row.label), row.id),
                Control::Check(row.id),
                false,
                row.value(draft) == Value::Check(true),
            );
            let mut node = source::checkbox_row(false);
            node.width = percent(100.);
            node.min_height = px(look.height);
            commands.entity(entity).try_insert(node);
            entity
        }
        Editor::Number { read, min, max, .. } => {
            rows::number(commands, skins, *row, [min, max], read(draft), look)
        }
        Editor::Choice { read, values, .. } => {
            rows::choice(commands, skins, *row, values, read(draft), look)
        }
    };
    if !row.enabled(draft) {
        commands
            .entity(entity)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    help::wrap(commands, skins, *row, entity)
}

#[derive(Component)]
pub(super) struct GraphicsStatus;

/// Sample actual Bevy updates rather than displaying the configured cap as FPS.
pub(super) fn graphics_status(
    mut labels: Query<&mut Text, With<GraphicsStatus>>,
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    clock: Option<Res<Time<Real>>>,
    mut sample: Local<(f64, u32)>,
) {
    let (Some(info), Some(clock)) = (adapter, clock) else {
        return;
    };
    if labels.is_empty() {
        *sample = (0., 0);
        return;
    }
    sample.0 += clock.delta_secs_f64();
    sample.1 += 1;
    for mut label in &mut labels {
        if sample.0 >= 0.5 {
            label.0 = format!(
                "Bevy / {:?}   ·   {:.1} FPS",
                info.backend,
                f64::from(sample.1) / sample.0
            );
        } else if label.0.is_empty() {
            label.0 = format!("Bevy / {:?}", info.backend);
        }
    }
    if sample.0 >= 0.5 {
        *sample = (0., 0);
    }
}
