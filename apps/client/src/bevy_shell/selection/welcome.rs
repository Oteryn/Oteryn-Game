//! Offer the previous choice only after the account directory confirms it.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::{bevy_shell::login::EntryArt, character_selection::CharacterRow};

pub(super) fn select(
    state: &mut PickerState,
    rows: &[CharacterRow],
    character: &str,
    channel: Option<&str>,
) {
    let Some(i) = rows
        .iter()
        .position(|row| row.available && row.character.character_id == character)
    else {
        return;
    };
    if channel.is_some_and(|id| !rows[i].channels.iter().any(|c| c.id == id)) {
        return;
    }
    state.selected = Some(i);
    state.worlds(rows);
    if let Some(id) = channel {
        let choice = state
            .route
            .channels
            .iter()
            .copied()
            .find(|entry| matches!(*entry,Entry::Channel(r,c) if rows[r].channels[c].id==id));
        let Some(choice) = choice else { return };
        state.choose(choice, rows);
    }
    state.proceed(rows);
    state.welcome = state.selected == Some(i);
}

pub(super) fn render(
    commands: &mut Commands,
    root: Entity,
    skin: &Skin,
    art: &EntryArt,
    request: &selection_bridge::SelectionRequest,
    state: &PickerState,
    focus: &mut InputFocus,
) {
    let Some(i) = state.selected else { return };
    let row = &request.rows[i];
    let full = || Node {
        position_type: PositionType::Absolute,
        width: percent(100.),
        height: percent(100.),
        ..default()
    };
    let size = state.viewport.as_vec2().max(Vec2::ONE);
    let extent = Vec2::new(1672., 941.);
    let crop = size * (extent / size).min_element();
    let start = (extent - crop) * 0.5;
    commands.spawn((
        sheet::styled("selection.welcome.scene", full()),
        ImageNode {
            rect: Some(Rect::from_corners(start, start + crop)),
            image_mode: bevy::ui::widget::NodeImageMode::Stretch,
            ..ImageNode::new(art.brook.clone())
        },
        Pickable::IGNORE,
        ChildOf(root),
    ));
    commands.spawn((
        sheet::styled("selection.welcome.shade", full()),
        Paint(Role::WelcomeShade),
        Pickable::IGNORE,
        ChildOf(root),
    ));
    let panel = commands
        .spawn((
            sheet::styled(
                "selection.welcome",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(8.5),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::FlexStart,
                    max_width: percent(80.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            TabGroup {
                order: 5,
                modal: true,
            },
            ChildOf(root),
        ))
        .id();
    let gold = Role::WelcomeAccent;
    let light = Role::WelcomeText;
    realm_view::label(commands, panel, &art.sans, "OSTATNIA POSTAĆ", 13., gold);
    realm_view::label(commands, panel, &art.serif, "Witaj ponownie", 48., light);
    realm_view::label(commands, panel, &art.serif, &row.character.name, 30., light);
    let info = commands
        .spawn((
            sheet::styled(
                "selection.welcome.place",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    realm_view::label(commands, info, &art.sans, &row.world_name, 15., gold);
    if let Some(j) = state.channel {
        let ch = &row.channels[j];
        realm_view::label(commands, info, &art.sans, &ch.name, 15., light);
        let ms = ch.ping_ms();
        let ping = realm_view::label(commands, info, &art.sans, &route::ping_text(ms), 14., light);
        commands.entity(ping).insert(route::PingCell {
            request: request.id,
            row: i,
            channel: j,
            displayed: ms,
        });
    } else {
        realm_view::label(commands, info, &art.sans, "Kanał automatyczny", 15., light);
    }
    let play = realm_view::button(
        commands,
        skin,
        request.id,
        Choice::Play,
        "Kontynuuj grę",
        220.,
        false,
        true,
        &art.sans,
    );
    let change = realm_view::button(
        commands,
        skin,
        request.id,
        Choice::Back,
        if state.route.fixed {
            "Wybierz postać"
        } else {
            "Zmień świat lub postać"
        },
        220.,
        false,
        false,
        &art.sans,
    );
    commands.entity(panel).add_children(&[play, change]);
    focus.set(play, FocusCause::Navigated);
}

#[test]
fn return_requires_available_roster_and_channel() -> Result<(), Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    crate::bevy_shell::preview_selection::open(&mut owner);
    let mut rows = owner.selection.pending().ok_or("preview")?.rows.clone();
    let mut state = PickerState {
        sorted: (0..rows.len()).collect(),
        ..default()
    };
    select(&mut state, &rows, "Arven", Some("not-in-directory"));
    assert!(!state.welcome);
    select(&mut state, &rows, "Arven", Some("veyra-2"));
    assert!(state.welcome);
    assert_eq!((state.selected, state.channel), (Some(1), Some(1)));
    assert!(state.back(&rows));
    assert!(!state.welcome);
    rows[1].available = false;
    select(&mut state, &rows, "Arven", None);
    assert!(!state.welcome);
    Ok(())
}
