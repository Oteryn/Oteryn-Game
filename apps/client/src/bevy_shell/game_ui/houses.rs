//! House catalogue, auctions, access lists and reviewed ownership transfers.
#[path = "houses_entrance_map.rs"]
mod entrance;
#[path = "houses_labels.rs"]
mod labels;
use super::*;
use labels::{label_for, polish};

use bevy::{
    input::keyboard::KeyboardInput,
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
use entrance::entrance_map;
use oteryn_client_ui::house::Panel;
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub(super) struct Field(pub usize);
#[derive(Component)]
struct Control {
    generation: u64,
    root: Entity,
    selection: Option<usize>,
}
#[derive(Resource, Default)]
pub(in crate::bevy_shell::game_ui) struct HouseWindow {
    generation: Option<u64>,
    open: bool,
    root: Option<Entity>,
    redraw: bool,
    language: Option<oteryn_client_ui::localization::Language>,
    model: Option<Panel>,
    activity_revision: u64,
    fields: [String; 8],
    request: Option<usize>,
    ownership: Option<crate::play::feature_0049_house::state::ownership::Ownership>,
    review: Option<oteryn_client_ui::house::sale::Confirmation>,
    feedback: String,
    map: bool,
    guildhalls: Option<bool>,
    rented: Option<bool>,
    order: Option<oteryn_client_ui::house::HouseOrder>,
    reordered: bool,
}
impl HouseWindow {
    pub(in crate::bevy_shell::game_ui) fn is_open(&self, generation: u64) -> bool {
        self.open && self.generation == Some(generation)
    }
    pub(in crate::bevy_shell::game_ui) fn navigate(&mut self, open: bool, generation: u64) {
        self.open = open;
        self.generation = Some(generation);
        self.request = None;
        self.review = None;
        self.map = false;
    }
}

/// Closes the entrance map without closing the house window.
const CLOSE_MAP: usize = 31;

pub(in crate::bevy_shell::game_ui) fn install(app: &mut App) {
    app.init_resource::<HouseWindow>()
        .add_systems(Update, (keyboard, project).chain())
        .add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
}
fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    editors: Query<(), With<EditableText>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<HouseWindow>,
) {
    let mut close = false;
    let open = events.read().any(|event| {
        close |= event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat;
        event.key_code == KeyCode::KeyH
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if close && state.root.is_some_and(|root| guard.allows(root)) {
        if let Some(play) = &owner.play {
            play.link.cancel_house_ownership_open_read();
        }
        state.open = false;
        state.request = None;
        state.review = None;
        state.map = false;
    }
    let requested = owner.take_house_request();
    if (requested
        || (open
            && keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
            && keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
            // Ctrl+Alt+Shift+H keeps its registered default, the cast chat window.
            && !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])))
        && !state.open
        && !owner.modal_active()
        && guard.allows_focus(focus.get())
        && focus.get().is_none_or(|entity| !editors.contains(entity))
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
    {
        state.generation = Some(owner.generation());
        state.open = true;
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<HouseWindow>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(Entity, &Field, &EditableText)>,
) {
    if state.generation != Some(owner.generation()) || owner.play.is_none() {
        state.open = false;
        state.review = None;
        state.map = false;
    }
    let ownership = owner
        .play
        .as_ref()
        .map(|play| play.link.house_ownership_panel());
    let mut projected = owner.play.as_ref().filter(|_| state.open).map(|play| {
        play.link.house_browse_all(false);
        play.link.house_panel()
    });
    let row = fields
        .iter()
        .find(|(_, field, _)| field.0 == 2)
        .map(|(_, _, text)| text.value().to_string());
    // A finished read restores its own row, so the typed one no longer counts.
    let reading = state.model.as_ref().is_some_and(|old| old.pending_acl_read);
    let dropped = !reading
        && projected
            .as_ref()
            .zip(row.as_ref())
            .is_some_and(|(panel, row)| {
                state.activity_revision == panel.activity_revision && panel.list_misplaced(row)
            });
    if dropped && let Some(play) = &owner.play {
        play.link.house_drop_list();
        projected = Some(play.link.house_panel());
    }
    if let Some(panel) = &projected
        && !dropped
        && !state.redraw
        && state.language == Some(oteryn_client_ui::localization::current())
        && state.activity_revision == panel.activity_revision
        && state.model.as_ref() == Some(&panel.model)
        && state.fields == panel.fields
        && state
            .ownership
            .as_ref()
            .map(|p| (&p.model, p.current_cursor(), p.page_cursor(-1)))
            == ownership
                .as_ref()
                .map(|p| (&p.model, p.current_cursor(), p.page_cursor(-1)))
    {
        return;
    }
    let same_house = projected.as_ref().is_some_and(|panel| {
        state.activity_revision == panel.activity_revision
            && state.model.as_ref().is_some_and(|old| {
                let new = &panel.model;
                old.world == new.world
                    && old.town == new.town
                    && old.index == new.index
                    && old.page.rows.get(old.index).map(|row| &row.house)
                        == new.page.rows.get(new.index).map(|row| &row.house)
            })
    });
    let acl_read_finished = reading
        && projected
            .as_ref()
            .is_some_and(|panel| !panel.model.pending_acl_read);
    let acl_loaded = acl_read_finished
        && projected
            .as_ref()
            .is_some_and(|panel| panel.model.acl_snapshot.is_some());
    // Only a door list binds the shared door/date editor to the reply.
    let door_loaded = acl_loaded
        && state
            .model
            .as_ref()
            .and_then(|model| model.pending.as_ref())
            .and_then(|command| {
                oteryn_session::property_services::house::decode_house_query(&command.payload).ok()
            })
            .and_then(|query| query.acl)
            .is_some_and(|read| {
                matches!(
                    read.selector,
                    oteryn_client_runtime::house::HouseAclSelector::Door { .. }
                )
            });
    // The typed row stands for the house it named when the player read the list.
    let replaced = !acl_read_finished
        && projected.as_ref().is_some_and(|panel| {
            state.activity_revision == panel.activity_revision
                && state
                    .model
                    .as_ref()
                    .zip(row.as_ref())
                    .is_some_and(|(old, row)| old.house_at(row) != panel.model.house_at(row))
        });
    let unselect = std::mem::take(&mut state.reordered) || replaced;
    if unselect
        && projected.is_some()
        && let Some(play) = &owner.play
    {
        play.link.house_unselect();
        projected = Some(play.link.house_panel());
    }
    let retain = |index: usize| {
        projected.as_ref().is_some_and(|panel| {
            state.activity_revision == panel.activity_revision
                && (same_house || !matches!(index, 2 | 4 | 6 | 7))
                // Even a refusal restores the requested row before any snapshot is loaded,
                // and a confirmation typed while it was loading confirms nothing.
                && !(acl_read_finished && matches!(index, 2 | 6))
                && !(unselect && index == 2)
                && !((unselect || dropped) && matches!(index, 4 | 6 | 7))
                && !(acl_loaded && matches!(index, 4 | 6))
                && !(door_loaded && index == 5)
                && panel.fields[index] == state.fields[index]
        })
    };
    let mut retained = [None; 8];
    for (entity, field, _) in &fields {
        if retain(field.0) {
            retained[field.0] = Some(entity);
            commands.entity(entity).remove::<ChildOf>();
        }
    }
    state.redraw = false;
    state.language = Some(oteryn_client_ui::localization::current());
    if let Some(root) = state.root.take() {
        if focus
            .get()
            .is_some_and(|entity| fields.contains(entity) && !retained.contains(&Some(entity)))
        {
            focus.clear();
        }
        commands.entity(root).despawn();
    }
    state.model = None;
    state.request = None;
    let Some(panel) = projected else {
        state.feedback.clear();
        return;
    };
    if state.activity_revision != panel.activity_revision {
        state.feedback.clear();
        state.review = None;
        state.map = false;
    }
    let mut message = labels::catalogue(&panel.model, state.guildhalls, state.rented, state.order);
    if let Some(model) = ownership.as_ref().map(|panel| &panel.model) {
        message.push_str(if polish() {
            "\nMoje domy i otrzymane oferty\n"
        } else {
            "\nOwnership / incoming transfers:\n"
        });
        if let Some(data) = model.data() {
            for (index, row) in data.rows.iter().enumerate() {
                message.push_str(&format!("{}. {}\n", index + 1, row.name));
            }
        }
        message.push_str(&labels::ownership(model));
    }
    if let Some(review) = &state.review {
        message.push('\n');
        message.push_str(review.text());
    }
    message.push('\n');
    message.push_str(&state.feedback);
    state.activity_revision = panel.activity_revision;
    state.ownership = ownership;
    let root = build(
        &mut commands,
        &skin,
        owner.generation(),
        &panel.fields,
        retained,
        &panel.model,
        &message,
    );
    let houses =
        oteryn_client_ui::house::filtered_map_houses(&panel.model, state.guildhalls, state.rented);
    state.map &= !houses.is_empty();
    if state.map {
        entrance_map(&mut commands, &skin, owner.generation(), root, &houses);
    }
    state.root = Some(root);
    state.fields = panel.fields;
    state.model = Some(panel.model);
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || state.root != Some(control.root)
        || owner.modal_active()
    {
        return;
    }
    if control.selection == Some(CLOSE_MAP) {
        state.map = false;
        state.redraw = true;
    } else if let Some(selection) = control.selection {
        state.request = Some(selection);
    } else {
        if let Some(play) = &owner.play {
            play.link.cancel_house_ownership_open_read();
        }
        state.open = false;
        state.review = None;
        state.map = false;
    }
}
fn finish(
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    fields: Query<(&Field, &EditableText)>,
) {
    let Some(selection) = state.request else {
        return;
    };
    if fields.iter().any(|(_, text)| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    }) {
        return;
    }
    state.request = None;
    if !state.open
        || state.generation != Some(owner.generation())
        || owner.modal_active()
        || state.root.is_none_or(|root| !guard.allows(root))
    {
        return;
    }
    let state = state.as_mut();
    let (Some(play), Some(model)) = (&owner.play, &state.model) else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link)
        || play.link.house_panel().activity_revision != state.activity_revision
    {
        return;
    }
    let mut values = state.fields.clone();
    for (field, text) in &fields {
        values[field.0] = text.value().to_string();
    }
    if selection == 10 {
        state.map = !play
            .link
            .house_map(state.activity_revision, model, values)
            .is_empty();
        state.review = None;
        state.redraw = true;
        return;
    }
    if (32..=39).contains(&selection) {
        play.link.house_browse_all(true);
        match selection {
            32 => state.guildhalls = Some(true),
            33 => state.guildhalls = Some(false),
            34 => state.guildhalls = None,
            35 => state.rented = Some(true),
            36 => state.rented = Some(false),
            37 => state.rented = None,
            38 => state.order = Some(oteryn_client_ui::house::HouseOrder::Name),
            _ => state.order = Some(oteryn_client_ui::house::HouseOrder::Area),
        }
        state.reordered = matches!(selection, 38 | 39);
        state.redraw = true;
        return;
    }
    if selection == 1 {
        state.redraw |= state.review.take().is_some();
        play.link
            .house_catalogue_next(state.activity_revision, model, &values[0], &values[1]);
        return;
    }
    if matches!(selection, 29 | 30) {
        if let Some(displayed) = &state.ownership
            && play.link.house_ownership_page_bound(
                state.activity_revision,
                displayed,
                if selection == 29 { 1 } else { -1 },
            )
        {
            state.review = None;
            state.redraw = true;
        }
        return;
    }
    if selection >= 20 {
        if state.ownership.as_ref().map(|panel| &panel.model)
            != Some(&play.link.house_ownership_panel().model)
        {
            state.review = None;
            return;
        }
        match selection {
            20 => {
                state.review = None;
                if play.link.house_ownership_panel().model.available() {
                    state.feedback.clear();
                    play.link.house_ownership_open();
                } else {
                    state.feedback =
                        label_for("House ownership is unavailable in this session").into();
                }
            }
            21..=26 => {
                state.review = None;
                let result = values[2]
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|row| row.checked_sub(1))
                    .ok_or(label_for("Select an ownership row").to_owned())
                    .and_then(|row| play.link.house_ownership_select(row).map_err(str::to_owned))
                    .and_then(|()| {
                        play.link.house_ownership_review(
                            (selection - 20) as u8,
                            [values[4].clone(), values[5].clone(), values[3].clone()],
                        )
                    });
                match result {
                    Ok(review) => {
                        state.review = Some(review);
                        state.feedback.clear();
                    }
                    Err(error) => state.feedback = error,
                }
            }
            27 | 28 => {
                if let Some(review) = state.review.take() {
                    play.link.house_ownership_confirm(review, selection == 27);
                }
                state.feedback.clear();
            }
            _ => {}
        }
        state.redraw = true;
    } else {
        if matches!(selection, 2..=13 | 16 | 17 | 19)
            && (state.guildhalls.is_some() || state.rented.is_some())
            && !values[2]
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| model.page.rows.get(n))
                .is_some_and(|row| {
                    oteryn_client_ui::house::matches_filters(row, state.guildhalls, state.rented)
                })
        {
            state.feedback = label_for("Select a house shown by the current filters").into();
            state.redraw = true;
            return;
        }
        if submit(
            &play.link,
            state.activity_revision,
            model,
            &state.fields,
            values,
            selection,
        ) {
            if matches!(selection, 15 | 18) {
                state.order = None;
            }
            if matches!(selection, 0 | 15 | 18)
                && (state.order.is_some() || state.guildhalls.is_some() || state.rented.is_some())
            {
                play.link.house_browse_all(true);
            }
            state.model = None;
        }
        state.review = None;
    }
}
pub(super) fn submit(
    link: &crate::play::PlayLink,
    revision: u64,
    expected: &Panel,
    expected_fields: &[String; 8],
    fields: [String; 8],
    selection: usize,
) -> bool {
    link.house_submit(revision, expected, expected_fields, fields, selection)
}

#[path = "houses_widgets.rs"]
mod widgets;
pub(super) use widgets::build;
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let entity = commands
        .spawn(source::text(text, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter),
            Node {
                width: percent(100.),
                min_width: px(0.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
