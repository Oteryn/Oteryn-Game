//! Account roster and the selected character's heraldic card. The account API
//! supplies no vocation or portrait. The same Oteryn crest identifies the game.
use super::super::selection_bridge::SelectionRequest;
use super::*;
use crate::bevy_shell::login::EntryArt;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui_bevy as source;

pub(super) fn crest(images: &mut Assets<Image>) -> Handle<Image> {
    use bevy::image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType};
    Image::from_buffer(
        include_bytes!("oteryn-crest.png"),
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        default(),
    )
    .map(|image| images.add(image))
    .unwrap_or_default()
}

pub(super) fn portraits(images: &mut Assets<Image>) -> [Handle<Image>; 3] {
    [
        include_bytes!("preview-maerith.png").as_slice(),
        include_bytes!("preview-arven.png").as_slice(),
        include_bytes!("preview-edran.png").as_slice(),
    ]
    .map(|bytes| realm_view::embedded_bitmap(images, bytes))
}
fn portrait(skin: &Skin, preview: bool, id: &str) -> Option<(Handle<Image>, &'static str)> {
    // The paintings belong to the preview's sample characters, never to a player's own.
    if !preview {
        return None;
    }
    let (index, role) = match id {
        "Maerith" => (0, "Rycerz"),
        "Arven" => (1, "Paladyn"),
        "Edran" => (2, "Druid"),
        _ => return None,
    };
    Some((skin.portraits[index].clone(), role))
}
fn portrait_image(image: Handle<Image>, aspect: f32, align: f32) -> ImageNode {
    let source = Vec2::new(430., 724.);
    let extent = Vec2::new(aspect, 1.);
    let size = extent * (source / extent).min_element();
    let offset = (source - size) * Vec2::new(0.5, align);
    ImageNode {
        rect: Some(Rect::from_corners(offset, offset + size)),
        image_mode: bevy::ui::widget::NodeImageMode::Stretch,
        ..ImageNode::new(image)
    }
}
fn options_changed(
    event: On<Activate>,
    controls: Query<&PickerControl>,
    guard: ModalGuard,
    mut state: ResMut<PickerState>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
        && state.request == Some(control.request_id)
        && state.route.stage == Stage::Characters
    {
        state.extra_actions = !state.extra_actions;
        state.revision = state.revision.wrapping_add(1);
    }
}
fn label(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    value: &str,
    size: f32,
    role: Role,
) -> Entity {
    commands
        .spawn((
            Text::new(value),
            Drawn::new(role),
            realm_view::ink(role),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(size),
                weight: bevy::text::FontWeight(600),
                font_variations: bevy::text::FontVariations::builder()
                    .set(bevy::text::FontVariationTag::WEIGHT, 600.)
                    .build(),
                ..default()
            },
            TextLayout::no_wrap(),
            sheet::styled(
                "selection.character.text",
                Node {
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

fn emblem(commands: &mut Commands, parent: Entity, skin: &Skin, width: f32) {
    commands.spawn((
        ImageNode::new(skin.crest.clone()),
        sheet::styled(
            "selection.crest",
            Node {
                width: px(width),
                height: px(width * 0.715),
                flex_shrink: 0.,
                ..default()
            },
        ),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}

/// A checkbox of the options row, with its caption.
fn toggle(
    commands: &mut Commands,
    (skin, sans): (&Skin, &Handle<Font>),
    (request_id, id): (u64, &str),
    caption: &str,
    on: bool,
) -> Entity {
    let toggle = commands
        .spawn((
            source::checkbox(source::checkbox_row(false)),
            PickerControl {
                request_id,
                id: id.into(),
            },
        ))
        .id();
    if on {
        commands.entity(toggle).insert(Checked);
    }
    let picture = if on { &skin.checked } else { &skin.unchecked };
    commands.spawn((source::checkbox_indicator(picture.clone()), ChildOf(toggle)));
    label(commands, toggle, sans, caption, 11., Role::SelectionMuted);
    toggle
}

#[allow(clippy::too_many_arguments)] // The active request, its interaction state and shared art are separate resources.
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skin,
    art: Option<&EntryArt>,
    request: &SelectionRequest,
    state: &PickerState,
    panel: Entity,
    focus: &mut InputFocus,
    scroll: ScrollPosition,
    preview: bool,
) -> Entity {
    let sans = art.map_or(&skin.font, |art| &art.sans);
    let serif = art.map_or(&skin.font, |art| &art.sans);
    let short = state.viewport.y <= 360;
    realm_view::heading(commands, panel, serif, sans, "Wybierz postać", "", short);
    let selected = state.selected.and_then(|i| request.rows.get(i));
    let channel = selected.and_then(|r| state.channel.and_then(|index| r.channels.get(index)));
    let summary = commands
        .spawn((
            sheet::styled(
                "selection.summary",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    label(
        commands,
        summary,
        sans,
        &format!(
            "{}  /  {}",
            selected.map_or("—", |r| r.world_name.as_str()),
            channel.map_or("Automatyczny", |c| c.name.as_str())
        ),
        12.,
        Role::CharacterAccent,
    );
    let fixed = state.route.fixed;
    // The statue's request accepts only a batch or a cancel.
    let training_only = request.training_only();
    if !fixed {
        let change = realm_view::button(
            commands,
            skin,
            request.id,
            Choice::Channel,
            "Zmień kanał",
            90.,
            false,
            false,
            sans,
        );
        commands.entity(summary).add_child(change);
    }
    let compact = state.viewport.x <= 650;
    let padding = if compact { 8. } else { 16. };
    let height = (state.order.len().clamp(1, 5) as f32) * 64. + 38.;
    let body = commands
        .spawn((
            sheet::styled(
                "selection.body",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(height),
                    padding: UiRect::horizontal(px(padding)),
                    column_gap: px(if compact { 10. } else { 22. }),
                    align_items: AlignItems::Stretch,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    let left = commands
        .spawn((
            sheet::styled(
                "selection.left",
                Node {
                    flex_basis: px(0.),
                    flex_grow: 1.58,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(body),
        ))
        .id();
    if state.pinned.is_some() {
        sort::header(commands, left, sans, request.id, state.sort);
    }
    let list = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            scroll,
            sheet::styled(
                "selection.list",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            ChildOf(left),
        ))
        .id();
    for &index in &state.order {
        let row = &request.rows[index];
        let selected = state.selected == Some(index);
        let profile = portrait(skin, preview, &row.character.character_id);
        let height = if short {
            37.
        } else if profile.is_some() {
            58.
        } else if state.outfits {
            66.
        } else {
            48.
        };
        let entry = commands
            .spawn((
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                Target {
                    request: request.id,
                    choice: Choice::Row(index),
                },
                PickerControl {
                    request_id: request.id,
                    id: format!("selection.row.{index}"),
                },
                sheet::styled(
                    "selection.row",
                    Node {
                        width: percent(100.),
                        height: px(height),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
                ChildOf(list),
            ))
            .observe(activate)
            .observe(row_click)
            .id();
        realm_view::style_row(commands, entry, selected, !row.available);
        if let Some((image, _)) = profile.as_ref()
            && art.is_none_or(|a| a.portraits)
            && !short
        {
            commands.spawn((
                portrait_image(image.clone(), 1., 0.12),
                sheet::styled(
                    "selection.portrait",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                Paint(Role::CharacterPortrait),
                Pickable::IGNORE,
                ChildOf(entry),
            ));
        } else if state.outfits && art.is_none_or(|a| a.portraits) {
            emblem(commands, entry, skin, 37.);
        }
        let copy = commands
            .spawn((
                sheet::styled(
                    "selection.row.content",
                    Node {
                        flex_grow: 1.,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::SpaceBetween,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                ChildOf(entry),
            ))
            .id();
        let role = if !row.available {
            "Niedostępna"
        } else if !training::suffix(state, index).is_empty() {
            "Trening"
        } else if preview {
            profile.as_ref().map_or("—", |(_, role)| *role)
        } else {
            row.character
                .vocation
                .as_deref()
                .filter(|v| !v.trim().is_empty() && !v.chars().any(char::is_control))
                .unwrap_or("—")
        };
        let role = match role {
            "vocation-0" => "Bez profesji",
            "vocation-1" => "Druid",
            "vocation-2" => "Rycerz",
            "vocation-3" => "Mnich",
            "vocation-4" => "Paladyn",
            "vocation-5" => "Czarodziej",
            other => other,
        };
        let level = row
            .character
            .level
            .filter(|n| *n > 0)
            .map_or_else(|| "Poz. —".to_string(), |n| format!("Poz. {n}"));
        let narrow = state.viewport.x < 470;
        let ink = if row.available {
            Role::SelectionText
        } else {
            Role::SelectionMuted
        };
        let name = label(commands, copy, sans, &row.character.name, 12., ink);
        let profession = label(commands, copy, sans, role, 12., ink);
        let rank = label(
            commands,
            copy,
            sans,
            &level,
            11.,
            if row.available && row.character.level.is_some() {
                Role::CharacterAccent
            } else {
                Role::SelectionMuted
            },
        );
        let world = label(commands, copy, sans, &row.world_name, 12., ink);
        for (e, w) in [(name, 33.), (profession, 26.), (rank, 20.), (world, 21.)] {
            commands.entity(e).entry::<Node>().and_modify(move |mut n| {
                n.width = percent(if narrow { 50. } else { w });
                n.flex_shrink = 0.;
                if e == world || (narrow && e == profession) {
                    n.justify_content = JustifyContent::FlexEnd;
                }
            });
        }
        commands
            .entity(copy)
            .entry::<Node>()
            .and_modify(move |mut n| {
                n.flex_basis = px(0.);
                if narrow {
                    n.flex_wrap = FlexWrap::Wrap;
                }
            });
        if let Some(pins) = &state.pinned {
            let pinned = pins.contains(&row.character.character_id);
            pin::button(commands, entry, sans, request.id, index, pinned);
        }
    }
    if state.order.is_empty() {
        label(
            commands,
            list,
            sans,
            "Brak postaci w tym świecie.",
            13.,
            Role::SelectionMuted,
        );
    }

    let options = commands.spawn(ChildOf(panel)).id();
    commands.entity(options).insert(sheet::styled(
        "selection.options",
        Node {
            display: if state.extra_actions || training_only {
                Display::Flex
            } else {
                Display::None
            },
            padding: UiRect::horizontal(px(padding)),
            align_items: AlignItems::Center,
            flex_wrap: FlexWrap::Wrap,
            height: if short { px(35.) } else { Val::Auto },
            overflow: if short {
                Overflow::scroll_y()
            } else {
                Overflow::visible()
            },
            flex_shrink: 0.,
            ..default()
        },
    ));
    if short {
        commands
            .entity(options)
            .insert((bevy::ui_widgets::ScrollArea, ScrollPosition::default()));
    }
    let emblems = toggle(
        commands,
        (skin, sans),
        (request.id, "selection.show_outfits"),
        "Pokaż emblematy",
        state.outfits,
    );
    commands
        .entity(emblems)
        .insert(OutfitToggle(request.id))
        .observe(toggle_outfits);
    let reconnect = toggle(
        commands,
        (skin, sans),
        (request.id, "selection.auto_reconnect"),
        "Wracaj do gry po śmierci",
        state.reconnect,
    );
    commands
        .entity(reconnect)
        .insert(ReconnectToggle(request.id))
        .observe(toggle_reconnect);
    commands.entity(options).add_children(&[emblems, reconnect]);
    if preview {
        for toggle in [emblems, reconnect] {
            commands.entity(toggle).insert(sheet::styled(
                "selection.option.hidden",
                Node {
                    display: Display::None,
                    ..default()
                },
            ));
        }
    }
    let unavailable = selected.is_none_or(|r| !r.available);
    let marked = state
        .selected
        .is_some_and(|i| !training::suffix(state, i).is_empty());
    let batch = format!("Trenuj wybrane ({})", state.marked.len());
    for (choice, caption, width, disabled) in [
        (Choice::Train, "Trening offline", 91., unavailable),
        (
            Choice::Mark,
            if marked {
                "Odznacz trening"
            } else {
                "Zaznacz trening"
            },
            102.,
            unavailable,
        ),
        (
            Choice::TrainMarked,
            batch.as_str(),
            128.,
            state.marked.is_empty(),
        ),
    ] {
        if training_only && matches!(choice, Choice::Train) {
            continue;
        }
        let take_focus = training_only && matches!(choice, Choice::Mark) && !disabled;
        let button = realm_view::button(
            commands, skin, request.id, choice, caption, width, disabled, false, sans,
        );
        commands.entity(options).add_child(button);
        if take_focus {
            focus.set(button, FocusCause::Navigated);
        }
    }
    let footer = commands
        .spawn((
            sheet::styled(
                "selection.footer",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_wrap: FlexWrap::Wrap,
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(px(padding), px(if short { 3. } else { 13. })),
                    ..default()
                },
            ),
            Paint(Role::CharacterFooter),
            Surface::Panel,
            ChildOf(panel),
        ))
        .id();
    for (choice, title, width, disabled) in [
        (
            Choice::Back,
            if compact {
                "Wstecz"
            } else {
                "Wróć do światów"
            },
            118_f32,
            false,
        ),
        (Choice::Create, "Nowa postać", 90., false),
        (Choice::Account, "Konto", 65., false),
        (Choice::Refresh, "Odśwież", 72., false),
        (Choice::Cancel, "Anuluj", 64., false),
        (Choice::Play, "Wejdź do gry", 105., unavailable),
    ] {
        let refused = training_only
            && matches!(
                choice,
                Choice::Create | Choice::Account | Choice::Refresh | Choice::Play
            );
        if refused {
            continue;
        }
        // The options row of a short window shows one line, so its way out sits in the footer,
        // as it does when going back to the Worlds asks the server again.
        let secondary = matches!(choice, Choice::Create | Choice::Account | Choice::Refresh)
            || matches!(choice, Choice::Cancel) && !short && !fixed;
        let way_out = if fixed {
            matches!(choice, Choice::Cancel)
        } else {
            matches!(choice, Choice::Back)
        };
        let parent = if secondary { options } else { footer };
        let play = matches!(choice, Choice::Play);
        let take_focus = (play && !disabled) || (way_out && unavailable);
        if play {
            let more = commands
                .spawn((
                    bevy::ui_widgets::Button,
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    PickerControl {
                        request_id: request.id,
                        id: "selection.more".into(),
                    },
                    sheet::styled(
                        "selection.more.button",
                        Node {
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                    ChildOf(footer),
                ))
                .observe(options_changed)
                .id();
            label(
                commands,
                more,
                sans,
                if state.extra_actions {
                    if compact { "Mniej" } else { "Mniej opcji" }
                } else {
                    if compact { "Więcej" } else { "Więcej opcji" }
                },
                13.,
                Role::SelectionMuted,
            );

            commands.spawn((
                sheet::styled(
                    "selection.footer.space",
                    Node {
                        flex_grow: 1.,
                        ..default()
                    },
                ),
                ChildOf(footer),
            ));
        }
        let width = if compact { width.min(88_f32) } else { width };
        let button = realm_view::button(
            commands, skin, request.id, choice, title, width, disabled, play, sans,
        );
        commands.entity(parent).add_child(button);
        if take_focus {
            focus.set(button, FocusCause::Navigated);
        }
    }
    list
}
