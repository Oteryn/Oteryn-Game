//! Shared desktop character picker over server-owned rows and the existing selector callback.
mod characters_view;
mod pin;
mod realm_view;
mod route;
mod sort;
mod welcome;
use crate::bevy_shell::ui::sheet;
use route::{Entry, Stage};
mod training;
use super::selection_bridge;
#[cfg(test)]
use super::selection_bridge::SelectionBridge;
use super::{
    game_ui::{
        CharacterPicker as Picker, GameModal,
        modal::ModalGuard,
        options::theme::{Drawn, Ink, Paint, Role, Surface},
    },
    owner::HostOwner,
};
use crate::character_selection::SelectionAction;
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    prelude::*,
    ui::{Checked, InteractionDisabled},
    ui_widgets::Activate,
};
#[cfg(test)]
use oteryn_client_ui_bevy as source;

/// Stable semantic identifiers for native UI audits; no character identity is exported.
#[derive(Component)]
pub(super) struct PickerControl {
    pub request_id: u64,
    pub id: String,
}
#[derive(Component, Clone)]
enum Choice {
    Row(usize),
    Route(Entry),
    Next,
    Back,
    Channel,
    Play,
    Train,
    /// Adds or removes the selected row in the offline-training batch.
    Mark,
    /// Trains every marked character, one after another.
    TrainMarked,
    Refresh,
    Create,
    Account,
    Cancel,
    /// Keeps this row's character at the top of the list, or releases it.
    Pin(usize),
    /// Sorts the list by this column, or turns its order around.
    Sort(u8),
}
#[derive(Component)]
struct Target {
    request: u64,
    choice: Choice,
}
#[derive(Resource, Default)]
pub(super) struct PickerState {
    request: Option<u64>,
    selected: Option<usize>,
    order: Vec<usize>,
    sorted: Vec<usize>,
    welcome: bool,
    extra_actions: bool,
    route: route::Route,
    viewport: UVec2,
    channel: Option<usize>,
    /// Show outfits: 66px rows with the outfit column, otherwise 29px rows.
    outfits: bool,
    /// Auto Reconnect After Death, as the options last had it.
    reconnect: bool,
    list: Option<Entity>,
    reveal_selection: bool,
    revision: u64,
    rendered: Option<(u64, u64)>,
    last_click: Option<(u64, usize, std::time::Instant)>,
    /// Rows marked for offline training with the channel chosen when marked, in marking order.
    marked: Vec<(usize, Option<usize>)>,
    /// Pinned character ids as last applied; `None` while this request offers no pins.
    pinned: Option<Vec<String>>,
    /// The column and the direction as last applied.
    sort: (u8, bool),
}
#[derive(Resource)]
pub(super) struct Skin {
    crest: Handle<Image>,
    portraits: [Handle<Image>; 3],
    world_shield: Handle<Image>,
    scene_frame: Handle<Image>,
    checked: Handle<Image>,
    unchecked: Handle<Image>,
    font: Handle<Font>,
}
/// The Show outfits checkbox of one request.
#[derive(Component)]
struct OutfitToggle(u64);
/// The automatic reconnect checkbox of one request.
#[derive(Component)]
struct ReconnectToggle(u64);

pub(super) fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    fallback: Option<Res<crate::bevy_shell::BuiltInFont>>,
) {
    commands.insert_resource(PickerState::default());
    commands.insert_resource(Skin {
        crest: characters_view::crest(&mut images),
        portraits: characters_view::portraits(&mut images),
        world_shield: realm_view::embedded_bitmap(
            &mut images,
            include_bytes!("selection/world-shield.png"),
        ),
        scene_frame: realm_view::embedded_bitmap(
            &mut images,
            include_bytes!("selection/scene-frame.png"),
        ),
        checked: assets.load("images/skin/classic/checkbox-checked.png"),
        unchecked: assets.load("images/skin/classic/checkbox-unchecked.png"),
        font: crate::bevy_shell::ui_font(&assets, fallback.is_some()),
    });
    commands.spawn((
        Picker,
        GameModal,
        GlobalZIndex(200),
        sheet::styled(
            "selection.overlay",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
        ),
        Paint(Role::SelectionScrim),
    ));
}
pub(super) fn poll(mut owner: NonSendMut<HostOwner>) {
    owner.selection.poll();
}

#[allow(clippy::too_many_arguments)] // Projection owns the picker state, its shared art, focus and live pings together.
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skin>,
    mut state: ResMut<PickerState>,
    mut roots: Query<(Entity, &mut Node), With<Picker>>,
    mut focus: ResMut<InputFocus>,
    (controls, scrolls): (Query<&PickerControl>, Query<&ScrollPosition>),
    mut pings: Query<(&mut route::PingCell, &mut Text)>,
    entry_art: Option<Res<super::login::EntryArt>>,
    brand: Option<Res<super::login::masthead::Brand>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut seen_account: Local<bool>,
) {
    let scale = scale.as_deref().map_or(1., |s| s.0).max(0.01);
    let (width, height) = windows
        .single()
        .map_or((1024., 720.), |w| (w.width() / scale, w.height() / scale));
    let viewport = Vec2::new(width, height).round().as_uvec2();
    if let Some(request) = owner.selection.topology_pending() {
        if state.request != Some(request.id) {
            *state = PickerState {
                request: Some(request.id),
                ..default()
            };
            state.route.worlds = (0..request.worlds.len()).map(Entry::World).collect();
            let index = request
                .worlds
                .iter()
                .position(|w| w.id == request.suggested_world)
                .unwrap_or(0);
            state.pick_directory(request, Entry::World(index));
        }
        let key = (request.id, state.revision);
        if state.rendered != Some(key)
            || state.viewport != viewport
            || entry_art.as_ref().is_some_and(|a| a.is_changed())
        {
            state.rendered = Some(key);
            state.viewport = viewport;
            for (root, mut node) in &mut roots {
                if node.display != Display::Flex {
                    node.display = Display::Flex;
                }
                commands.entity(root).despawn_children();
                let board = entry_art.as_deref().map_or(root, |art| {
                    realm_view::backdrop(&mut commands, root, art, &skin.scene_frame, width, height)
                });
                let panel = realm_view::panel(&mut commands, true, height);
                commands
                    .entity(panel)
                    .insert((Name::new("selection.topology"), ChildOf(board)));
                let directory = realm_view::Directory {
                    id: request.id,
                    invalid: request.invalid,
                    rows: request
                        .worlds
                        .iter()
                        .map(|w| realm_view::DirectoryRow {
                            world_name: &w.name,
                            channels: &w.channels,
                        })
                        .collect(),
                };
                let scroll = state
                    .list
                    .and_then(|e| scrolls.get(e).ok())
                    .cloned()
                    .unwrap_or_default();
                state.list = Some(realm_view::render(
                    &mut commands,
                    &skin,
                    directory,
                    &state,
                    panel,
                    &mut focus,
                    entry_art.as_deref(),
                    width,
                    scroll,
                ));
                if let Some(brand) = brand.as_deref() {
                    super::login::masthead::spawn(
                        &mut commands,
                        root,
                        brand,
                        super::login::masthead::Stage::Realms,
                    );
                }
            }
        }
        return;
    }
    let Some(request) = owner.selection.pending() else {
        if focus
            .get()
            .is_some_and(|entity| controls.get(entity).is_ok())
        {
            focus.clear();
        }
        for (root, mut node) in &mut roots {
            if node.display != Display::None {
                node.display = Display::None;
            }
            if state.request.is_some() {
                commands.entity(root).despawn_children();
            }
        }
        // A Refresh leaves a frame without a request; the outfit choice stays.
        *state = PickerState {
            outfits: state.outfits,
            ..default()
        };
        return;
    };
    let preview = owner.selection.preview_active();
    let pins = pin::offered(request, &owner.settings.preferences, preview);
    let saved = owner.settings.preferences.miscellaneous;
    let sort = (saved.character_sort_column, saved.character_sort_descending);
    if state.request != Some(request.id) {
        let outfits = state.outfits;
        let preferences = &owner.settings.preferences;
        let order = pin::roster_order(request, preferences, preview, pins);
        *state = PickerState {
            request: Some(request.id),
            selected: request
                .rows
                .iter()
                .position(|row| row.available && row.character.character_id == request.preselect)
                .or_else(|| order.iter().copied().find(|&i| request.rows[i].available)),
            sorted: order,
            pinned: pins.map(<[String]>::to_vec),
            sort,
            outfits,
            reveal_selection: true,
            ..PickerState::default()
        };
        state.worlds(&request.rows);
        if owner.selection.chosen_directory
            && !preview
            && !request.training_only()
            && request.rows.iter().all(|r| r.channels.len() <= 1)
        {
            state.route.fixed = true;
            state.route.channel = request
                .rows
                .iter()
                .find_map(|r| r.channels.first())
                .map(|c| c.id.clone());
            state.proceed(&request.rows);
        }
        if !preview && !request.training_only() && !*seen_account {
            *seen_account = true;
            let prefs = preferences.miscellaneous;
            if prefs.stay_logged_in && prefs.remember_device && entry_art.is_some() {
                let settings = &owner.login.form.settings;
                let device = crate::device_login::DeviceLogin::configured(
                    &settings.platform_url,
                    &settings.oauth_client_id,
                    true,
                );
                if let Some(SelectionAction::Play {
                    character_id,
                    channel_id,
                }) = device.returning_choice(&request.rows)
                {
                    welcome::select(
                        &mut state,
                        &request.rows,
                        &character_id,
                        channel_id.as_deref(),
                    );
                }
            }
        }
    }
    // A pin or heading press, or the saved settings arriving late, reorders the open list.
    if state.pinned.as_deref() != pins || state.sort != sort {
        state.sorted = pin::roster_order(request, &owner.settings.preferences, preview, pins);
        state.pinned = pins.map(<[String]>::to_vec);
        state.sort = sort;
        if state.route.stage == Stage::Characters {
            state.list_rows(&request.rows);
        }
        state.reveal_selection = true;
        state.last_click = None;
        state.revision = state.revision.wrapping_add(1);
    }
    if state.outfits != saved.show_character_emblems {
        state.outfits = saved.show_character_emblems;
        state.reveal_selection = true;
        state.revision = state.revision.wrapping_add(1);
    }
    let reconnect = owner.settings.preferences.game_window.auto_reconnect;
    if state.reconnect != reconnect {
        state.reconnect = reconnect;
        state.reveal_selection = true;
        state.revision = state.revision.wrapping_add(1);
    }
    for (mut cell, mut text) in &mut pings {
        if cell.request == request.id
            && let Some(ch) = request
                .rows
                .get(cell.row)
                .and_then(|r| r.channels.get(cell.channel))
        {
            let ms = ch.ping_ms();
            if cell.displayed != ms {
                cell.displayed = ms;
                text.0 = route::ping_text(ms);
            }
        }
    }
    if state.viewport != viewport {
        state.viewport = viewport;
        state.revision = state.revision.wrapping_add(1);
        state.reveal_selection = true;
    }
    let key = (request.id, state.revision);
    if state.rendered == Some(key) && !entry_art.as_ref().is_some_and(|a| a.is_changed()) {
        return;
    }
    for (root, mut node) in &mut roots {
        if node.display != Display::Flex {
            node.display = Display::Flex;
        }
        commands.entity(root).despawn_children();
        if state.welcome
            && let Some(art) = entry_art.as_deref()
        {
            welcome::render(&mut commands, root, &skin, art, request, &state, &mut focus);
            if let Some(brand) = brand.as_deref() {
                super::login::masthead::spawn(
                    &mut commands,
                    root,
                    brand,
                    super::login::masthead::Stage::Characters,
                );
            }
            continue;
        }
        let directory = state.route.stage != Stage::Characters;
        let board = entry_art.as_deref().map_or(root, |art| {
            realm_view::backdrop(&mut commands, root, art, &skin.scene_frame, width, height)
        });
        let panel = realm_view::panel(&mut commands, directory, height);
        commands.entity(board).add_child(panel);
        if let Some(brand) = brand.as_deref()
            && height > 260.
        {
            let stage = if directory {
                super::login::masthead::Stage::Realms
            } else {
                super::login::masthead::Stage::Characters
            };
            super::login::masthead::spawn(&mut commands, root, brand, stage);
        }
        if directory {
            let scroll = state
                .list
                .and_then(|e| scrolls.get(e).ok())
                .cloned()
                .unwrap_or_default();
            state.list = Some(realm_view::render(
                &mut commands,
                &skin,
                realm_view::Directory {
                    id: request.id,
                    invalid: false,
                    rows: request
                        .rows
                        .iter()
                        .map(|r| realm_view::DirectoryRow {
                            world_name: &r.world_name,
                            channels: &r.channels,
                        })
                        .collect(),
                },
                &state,
                panel,
                &mut focus,
                entry_art.as_deref(),
                width,
                scroll,
            ));
            continue;
        }
        let scroll = state
            .list
            .and_then(|e| scrolls.get(e).ok())
            .cloned()
            .unwrap_or_default();
        state.list = Some(characters_view::render(
            &mut commands,
            &skin,
            entry_art.as_deref(),
            request,
            &state,
            panel,
            &mut focus,
            scroll,
            preview,
        ));
    }
    state.rendered = Some(key);
}
impl PickerState {
    /// The world picker control that a run aiming at `world` and `channel` presses next: a row
    /// until that pair is selected, then the confirm button.
    pub(super) fn directory_step(
        &self,
        request: u64,
        world: usize,
        channel: usize,
    ) -> Option<String> {
        if self.request != Some(request) {
            return None;
        }
        let row = |entries: &[Entry], wanted: Entry| entries.iter().position(|&e| e == wanted);
        if self.route.world_row != Some(world) {
            return row(&self.route.worlds, Entry::World(world))
                .map(|index| format!("selection.world.{index}"));
        }
        let index = row(&self.route.channels, Entry::Channel(world, channel))?;
        Some(if index == self.route.channel_cursor {
            "selection.next".into()
        } else {
            format!("selection.channel.{index}")
        })
    }
    fn browse_directory(&mut self, forward: bool, req: &selection_bridge::TopologyRequest) {
        let entries = if self.route.stage == Stage::Worlds {
            &self.route.worlds
        } else {
            &self.route.channels
        };
        let cursor = self.route.cursor();
        let next = if forward {
            cursor.checked_add(1)
        } else {
            cursor.checked_sub(1)
        };
        if let Some(&entry) = next.and_then(|next| entries.get(next)) {
            self.pick_directory(req, entry);
            self.reveal_selection = true;
        }
    }

    fn pick_directory(&mut self, req: &selection_bridge::TopologyRequest, entry: Entry) {
        match entry {
            Entry::World(i) if i < req.worlds.len() => {
                self.route.world_row = Some(i);
                self.route.world_cursor = i;
                self.route.stage = Stage::Worlds;
                self.route.channels = (0..req.worlds[i].channels.len())
                    .map(|j| Entry::Channel(i, j))
                    .collect();
                self.route.channel_cursor = 0;
                self.route.channel = req.worlds[i].channels.first().map(|c| c.id.clone());
            }
            Entry::Channel(i, j) if self.route.channels.contains(&entry) => {
                self.route.channel_cursor = j;
                self.route.stage = Stage::Channels;
                self.route.channel = Some(req.worlds[i].channels[j].id.clone());
            }
            _ => return,
        }
        self.revision = self.revision.wrapping_add(1);
    }
}
/// One list line: fixed-width cells, a `None` width fills the remaining space.
/// The widget scrolls from the laid-out row bounds, which account for outfit height and zoom.
pub(super) fn reveal_selection(
    mut commands: Commands,
    mut state: ResMut<PickerState>,
    mut lists: Query<(&Children, &ComputedNode, &mut ScrollPosition)>,
) {
    if std::mem::take(&mut state.reveal_selection)
        && let Some(list) = state.list
        && let Ok((rows, node, mut scroll)) = lists.get_mut(list)
        && let Some(position) = (if state.route.stage == Stage::Characters {
            state
                .selected
                .and_then(|index| state.order.iter().position(|&row| row == index))
        } else {
            Some(state.route.cursor())
        })
        && let Some(&entity) = rows.get(position)
    {
        // A rebuilt list can be shorter than the requested scroll offset.
        scroll.0.y = node.scroll_position.y * node.inverse_scale_factor();
        commands.trigger(bevy::ui_widgets::ScrollIntoView { entity });
    }
}

fn toggle_outfits(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    toggles: Query<&OutfitToggle>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<PickerState>,
) {
    if guard.allows(event.source)
        && let Ok(toggle) = toggles.get(event.source)
        && state.request == Some(toggle.0)
    {
        let mut preferences = owner.settings.preferences.clone();
        preferences.miscellaneous.show_character_emblems = event.value;
        owner.settings.apply(preferences);
        state.outfits = event.value;
        state.reveal_selection = true;
        state.revision = state.revision.wrapping_add(1);
    }
}
/// `autoReconnectButton` of OTClient's `characterlist.lua`; `render` shows what was saved.
fn toggle_reconnect(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    toggles: Query<&ReconnectToggle>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    state: Res<PickerState>,
) {
    if guard.allows(event.source)
        && let Ok(toggle) = toggles.get(event.source)
        && state.request == Some(toggle.0)
    {
        let mut preferences = owner.settings.preferences.clone();
        preferences.game_window.auto_reconnect = event.value;
        owner.settings.apply(preferences);
    }
}
fn tag_button(commands: &mut Commands, entity: Entity, request: u64, choice: Choice) {
    let id = match &choice {
        Choice::Row(index) => format!("selection.row.{index}"),
        Choice::Route(_) => "selection.route".into(),
        Choice::Back => "selection.back".into(),
        Choice::Next => "selection.next".into(),
        Choice::Channel => "selection.channel".into(),
        Choice::Play => "selection.play".into(),
        Choice::Train => "selection.training".into(),
        Choice::Mark => "selection.training.mark".into(),
        Choice::TrainMarked => "selection.training.batch".into(),
        Choice::Refresh => "selection.refresh".into(),
        Choice::Account => "selection.account".into(),
        Choice::Create => "selection.create".into(),
        Choice::Cancel => "selection.cancel".into(),
        Choice::Pin(index) => format!("selection.pin.{index}"),
        Choice::Sort(column) => format!("selection.sort.{column}"),
    };
    commands
        .entity(entity)
        .insert((
            Target { request, choice },
            PickerControl {
                request_id: request,
                id,
            },
        ))
        .observe(activate)
        .observe(row_click);
}
mod interaction;
pub(super) use interaction::keyboard;
use interaction::{activate, row_click};

#[cfg(test)]
mod tests;
