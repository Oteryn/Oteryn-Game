//! Source-skinned HUD over the retained admitted session owners.
use super::super::{controls::WindowRequest, owner::HostOwner, ui::Skins};
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::{prelude::*, ui::InteractionDisabled, ui_widgets::Activate};
use oteryn_client_ui::battle::Action;
use oteryn_client_ui_bevy as source;
use oteryn_session::{ChaseMode, EntityRef, FightMode};

#[path = "hud/battle.rs"]
pub mod battle;
pub(super) use battle::Glyphs;
#[path = "hud/blessings.rs"]
pub mod blessings;
mod death_report;
pub mod monk_points;
pub mod shield_bar;
#[path = "hud/skills.rs"]
pub mod skills;
use super::shared::EquipmentWidget;
#[path = "hud/status_icons.rs"]
pub mod status_icons;
#[path = "hud/top_bar.rs"]
pub mod top_bar;
#[path = "hud/vip.rs"]
pub mod vip;
#[derive(Clone, Copy, Component)]
pub struct HudAction {
    pub generation: u64,
    pub command: Command,
}
#[derive(Clone, Copy)]
pub enum Command {
    Attack(EntityRef),
    Stop,
    Fight(FightMode),
    Chase(ChaseMode),
    Secure(bool),
    Expert(u8),
    ToggleExpert,
    /// The name of the active battle list.
    BattleListRename,
    /// The name of this list.
    BattleListName(usize),
    BattleListNew,
    BattleListClear(usize),
    BattleListClose(usize),
    /// Opens the battle list menu (`battle::menu`).
    BattleMenu,
    /// Orders the active battle list.
    BattleSort(crate::play::feature_0017_attack::view::BattleSort),
    BattleToggleFilters,
    /// Toggles a type filter of the battle list of the button.
    BattleFilter(battle::Filter),
    Analyser(oteryn_client_ui::analyser::Tool),
}
/// A combat control of the inventory widget; it is kept across frames, so its generation and
/// secure target follow the live session.
#[derive(Component)]
pub struct CombatControl;

#[derive(Component)]
pub struct ExpertControls;
#[derive(Resource, Default)]
struct ExpertVisibility(Option<u64>);

/// Combat controls outside the expert group.
type ExpertToggles<'w, 's> = Query<
    'w,
    's,
    (&'static HudAction, &'static Node),
    (With<CombatControl>, Without<ExpertControls>),
>;

/// Shows or hides the expert PvP controls; without the server's confirmed modes there are none.
fn toggle_expert(
    owner: &HostOwner,
    offline: bool,
    visibility: &mut ExpertVisibility,
    equipment: &mut EquipmentWidget,
) {
    let confirmed = owner.play.as_ref().is_some_and(|play| {
        let state = play.link.pvp_expert_panel();
        state.selected && state.confirmed.is_some()
    });
    if !offline && !confirmed {
        return;
    }
    let shown = !equipment.minimised && visibility.0 == Some(owner.generation());
    equipment.minimised = false;
    visibility.0 = (!shown).then_some(owner.generation());
}
fn expert_key(
    owner: NonSend<HostOwner>,
    mut visibility: ResMut<ExpertVisibility>,
    mut equipment: ResMut<EquipmentWidget>,
) {
    if owner.take_window_request(WindowRequest::ToggleExpertPvp) {
        toggle_expert(&owner, false, &mut visibility, &mut equipment);
    }
}

/// The panel opens the way the character left it, and each later change is saved.
fn remember_minimised(
    mut owner: NonSendMut<HostOwner>,
    mut widget: ResMut<EquipmentWidget>,
    mut seen: Local<Option<bool>>,
) {
    if owner.settings.preference_transfer_pending() {
        return;
    }
    let saved = owner.settings.preferences.inventory_minimised;
    if *seen != Some(saved) {
        *seen = Some(saved);
        if widget.minimised != saved {
            widget.minimised = saved;
        }
    } else if widget.minimised != saved {
        *seen = Some(widget.minimised);
        let mut preferences = owner.settings.preferences.clone();
        preferences.inventory_minimised = widget.minimised;
        owner.settings.apply(preferences);
    }
}

fn project_expert_group(
    owner: NonSend<HostOwner>,
    visibility: Res<ExpertVisibility>,
    widget: Res<EquipmentWidget>,
    toggle: ExpertToggles,
    mut groups: Query<&mut Node, With<ExpertControls>>,
) {
    for mut group in &mut groups {
        let display = if !widget.minimised
            && visibility.0 == Some(owner.generation())
            && toggle.iter().any(|(action, node)| {
                matches!(action.command, Command::ToggleExpert) && node.display != Display::None
            }) {
            Display::Grid
        } else {
            Display::None
        };
        if group.display != display {
            group.display = display;
        }
    }
}
// Classic 176 px sidebar, including the enclosing panel's 2 px inset.
const SIDE_INSET: f32 = 2.;
use super::otui;
const COMBAT_BUTTON: f32 = otui::COMBAT;
const COMBAT_GAP: f32 = otui::COMBAT_GAP;
const COMBAT_COLUMN: f32 = 2. * COMBAT_BUTTON + COMBAT_GAP;
/// OTClient leaves four more pixels above the equipment than the Tibia client.
const INVENTORY_HEIGHT: f32 = otui::INVENTORY - 4.;
#[derive(Component)]
pub struct VitalLabel(pub bool);
#[derive(Component)]
pub struct VitalFill(pub bool);
#[derive(Clone, Copy, Component)]
pub enum InfoText {
    Status,
}

pub fn install(app: &mut App) {
    blessings::spawn(app);
    skills::install(app);
    app.init_resource::<DevOverlay>()
        .init_resource::<ExpertVisibility>()
        .init_resource::<EquipmentWidget>()
        .init_resource::<shield_bar::ManaShield>()
        // The frame around a creature on the map; the window of the client brings both itself.
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>();
    vip::install(app);
    app.add_systems(
        PreUpdate,
        layout::follow_layout.run_if(resource_exists::<crate::bevy_shell::ui::window_tree::Live>),
    );
    app.add_systems(Update, (monk_points::attach, monk_points::project).chain());
    app.add_systems(
        Startup,
        setup.after(super::setup).after(super::super::ui::setup),
    )
    .add_systems(
        Update,
        (
            project,
            layout::project_resources,
            layout::project_inventory,
            death_report::project,
            battle::project,
            (remember_minimised, expert_key, project_expert_group).chain(),
            battle::marks::captions,
            battle::marks::hover,
            battle::portrait::project,
            status_icons::project_live_feedback,
            (status_icons::project, status_icons::shrink::run).chain(),
            status_icons::monk_hint,
            top_bar::equipped_weapon,
            shield_bar::observe,
            top_bar::project,
            shield_bar::project,
            top_bar::project_skills,
            top_bar::project_style,
        )
            .chain(),
    )
    .add_observer(activate)
    .add_observer(battle::menu::button)
    .add_observer(battle::menu::window);
    battle::rename::install(app);
}
/// The developer overlay over the game window (status line, world and channel ids, combat
/// state); it is shown only when `OTERYN_DEV_OVERLAY=1`.
#[derive(Resource, Clone, Copy)]
pub struct DevOverlay(pub bool);
impl Default for DevOverlay {
    fn default() -> Self {
        Self(std::env::var("OTERYN_DEV_OVERLAY").is_ok_and(|value| value == "1"))
    }
}
/// Classic sidebar: a 12x11 symbol, a 90x11 bar and a 44 px current value.
const STATUS_ICON: Vec2 = Vec2::new(otui::ICON_W, otui::ICON_H);
const STATUS_BAR: Vec2 = Vec2::new(otui::HP_W, otui::HP_H);
const STATUS_VALUE: f32 = otui::VALUE_W;
/// The monk row of the status widget, shown only while the character has harmony or serene.
#[derive(Component)]
pub struct MonkRow;
#[derive(Component)]
pub struct MonkLabel;
#[derive(Component)]
pub struct SereneIcon;
#[derive(Component)]
pub struct HarmonyIcon;
pub mod layout;
use layout::setup;
pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    command: Command,
    label: &str,
    width: f32,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            HudAction {
                generation,
                command,
            },
        ))
        .id();
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    entity
}
#[allow(clippy::too_many_arguments)]
fn activate(
    event: On<Activate>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    guard: ModalGuard,
    actions: Query<(&HudAction, Option<&super::hud_panes::OfList>)>,
    mut owner: NonSendMut<HostOwner>,
    mut expert_visibility: ResMut<ExpertVisibility>,
    mut equipment: ResMut<EquipmentWidget>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok((action, of)) = actions.get(event.entity) else {
        return;
    };
    if owner.modal_active() || action.generation != owner.generation() {
        return;
    }
    // Battle list filters edit the saved list of their window, a menu the active one; the
    // session mailbox takes them over on the next settings sync.
    match action.command {
        Command::BattleMenu => return,
        Command::BattleFilter(_) | Command::BattleToggleFilters | Command::BattleSort(_) => {
            let Some(active) = owner
                .play
                .as_ref()
                .map(|play| play.link.active_battle_list())
            else {
                return;
            };
            let index = of.map_or(active, |list| list.0);
            let mut preferences = owner.settings.preferences.clone();
            let Some(list) = preferences.battle_lists.get_mut(index) else {
                return;
            };
            if let Command::BattleFilter(filter) = action.command {
                match filter {
                    battle::Filter::Players => list.players = !list.players,
                    battle::Filter::Monsters => list.creatures = !list.creatures,
                    battle::Filter::Npcs => list.hide_npcs = !list.hide_npcs,
                    battle::Filter::NonSkull => list.hide_non_skull = !list.hide_non_skull,
                    battle::Filter::Party => list.hide_party = !list.hide_party,
                    battle::Filter::Guild => {
                        use crate::play::feature_0017_attack::view::GuildFilter;
                        list.guild = if list.guild == GuildFilter::OutsideGuild {
                            GuildFilter::Any
                        } else {
                            GuildFilter::OutsideGuild
                        };
                    }
                    battle::Filter::Summons => list.hide_summons = !list.hide_summons,
                    battle::Filter::Vocation(family) => {
                        if !list.hidden_vocations.remove(&family) {
                            list.hidden_vocations.insert(family);
                        }
                    }
                }
            } else if let Command::BattleSort(sort) = action.command {
                // setFilter: the checked order goes off, and by name is what remains.
                use crate::play::feature_0017_attack::view::BattleSort;
                list.sort = if list.sort == sort {
                    BattleSort::Name
                } else {
                    sort
                };
            } else {
                list.filters_collapsed = !list.filters_collapsed;
            }
            owner.settings.apply(preferences);
            return;
        }
        _ => {}
    }
    let Some(play) = &owner.play else { return };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    match action.command {
        Command::Attack(target) => {
            if play.view.battle_row_use_with(&play.link, target) {
                return;
            }
            let attacking = play
                .link
                .battle_panel()
                .combat
                .is_some_and(|combat| combat.target == Some(target));
            if attacking {
                // The server may refuse this target and keep the last one: only an attack on
                // this creature ends.
                play.link.request_context_combat(target, true);
            } else {
                play.link.battle_request(Action::Attack(target));
            }
        }
        Command::Stop => play.link.battle_request(Action::Stop),
        Command::Fight(mode) => play.link.battle_request(Action::Fight(mode)),
        Command::Chase(mode) => play.link.battle_request(Action::Chase(mode)),
        Command::Secure(secure) => battle::request_pvp(&play.link, Some(secure), None),
        Command::ToggleExpert => {
            // Only the local expander is interactive in the offline HUD.
            #[cfg(feature = "live-ui")]
            let offline = preview.is_some() && play.view.preference_character().is_none();
            #[cfg(not(feature = "live-ui"))]
            let offline = false;
            toggle_expert(&owner, offline, &mut expert_visibility, &mut equipment);
        }
        Command::Expert(mode) => battle::request_pvp(&play.link, None, Some(mode)),
        Command::BattleListRename => play.link.battle_list_name_edit(),
        Command::BattleListName(index) => {
            if play.link.battle_select_list(index) {
                play.link.battle_list_name_edit();
            }
        }
        Command::BattleListNew => play.link.battle_list_add(),
        Command::BattleListClear(index) => play.link.battle_list_clear(index),
        Command::BattleListClose(index) => play.link.battle_list_remove(index),
        Command::BattleMenu
        | Command::BattleToggleFilters
        | Command::BattleSort(_)
        | Command::BattleFilter(_) => {
            unreachable!("settings actions return before combat dispatch")
        }
        Command::Analyser(tool) => {
            super::analyser::open(&owner, tool);
        }
    }
}
// Bevy's independent queries separate projected vitals, public text and action state.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    (owner, playback): (
        NonSend<HostOwner>,
        Option<NonSend<crate::bevy_shell::audio::Playback>>,
    ),
    mut labels: Query<(&VitalLabel, &mut Text), (Without<InfoText>, Without<MonkLabel>)>,
    mut info: Query<(&InfoText, &mut Text), (Without<VitalLabel>, Without<MonkLabel>)>,
    mut monk: (
        Query<&mut Text, With<MonkLabel>>,
        Query<&mut Node, (With<MonkRow>, Without<VitalFill>)>,
        Query<(&mut Visibility, Has<SereneIcon>), Or<(With<SereneIcon>, With<HarmonyIcon>)>>,
    ),
    mut fills: Query<(&VitalFill, &mut Node), Without<MonkRow>>,
    mut actions: Query<(Entity, &mut HudAction, Has<InteractionDisabled>), Without<CombatControl>>,
    mut controls: Query<
        (
            Entity,
            &mut HudAction,
            &mut BorderColor,
            &mut Node,
            Has<bevy::ui::Checked>,
            Option<&ImageNode>,
            Has<super::art::ArtSlot>,
        ),
        (With<CombatControl>, Without<VitalFill>, Without<MonkRow>),
    >,
    mut entered: Local<Option<u64>>,
) {
    let Some(play) = &owner.play else {
        *entered = None;
        return;
    };
    let generation = owner.generation();
    if *entered != Some(generation) {
        play.link.skills_widget_request();
        *entered = Some(generation);
    }
    let vitals = play.link.actor_vitals();
    // Preview values belong only to the rendered HUD, never to the session mailbox.
    #[cfg(feature = "live-ui")]
    let vitals = vitals.or_else(|| {
        (preview.is_some() && play.view.preference_character().is_none()).then(|| {
            oteryn_session::ActorVitals {
                health: 155,
                max_health: 155,
                mana: 60,
                max_mana: 60,
                ..default()
            }
        })
    });
    for (label, mut text) in &mut labels {
        let value = vitals.map(|v| {
            if label.0 {
                (v.mana, v.max_mana)
            } else {
                (v.health, v.max_health)
            }
        });
        // Tibia shows the current value only.
        let next = if owner.settings.preferences.resource_hud.values {
            value.map_or_else(|| "—".into(), |(current, _)| current.to_string())
        } else {
            String::new()
        };
        if text.0 != next {
            text.0 = next;
        }
    }
    for (fill, mut node) in &mut fills {
        let value = vitals.map(|v| {
            if fill.0 {
                (v.mana, v.max_mana)
            } else {
                (v.health, v.max_health)
            }
        });
        let width = value
            .filter(|(_, max)| *max > 0)
            .map_or(0., |(current, max)| {
                current.min(max) as f32 / max as f32 * 100.
            });
        let width = percent(width);
        if node.width != width {
            node.width = width;
        }
    }
    let harmony = vitals
        .filter(|v| owner.settings.preferences.show_harmony && (v.harmony > 0 || v.serene))
        .map(|v| v.harmony.to_string());
    let serene = owner.settings.preferences.show_serene && vitals.is_some_and(|v| v.serene);
    for mut text in &mut monk.0 {
        let next = harmony.clone().unwrap_or_default();
        if text.0 != next {
            text.0 = next;
        }
    }
    for mut node in &mut monk.1 {
        let display = if harmony.is_some() || serene {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (mut visibility, is_serene) in &mut monk.2 {
        let shown = if is_serene { serene } else { harmony.is_some() };
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    for (kind, mut text) in &mut info {
        let next = match kind {
            InfoText::Status => {
                let line = if owner.settings.preferences.compact_status {
                    play.view.compact_hud_status(vitals.as_ref())
                } else {
                    status_line(play, playback.as_ref().and_then(|audio| audio.status()))
                };
                let mut text = format!("{line}\n{}", play.view.combat_status());
                super::super::owner::append_play_advice(&mut text, &play.link.outcome_advice());
                text
            }
        };
        if text.0 != next {
            text.0 = next;
        }
    }
    let blocked = owner.modal_active() || play.view.gameplay_input_blocked(&play.link);
    let analyser_blocked = !play.link.analyser_panel().selected;
    let combat = play.link.battle_panel().combat;
    let pvp = play.link.pvp_expert_panel();
    let expert = pvp.confirmed.filter(|_| pvp.selected);
    // Keep the real capability and command guards. Preview reveals disabled
    // controls for layout inspection without inventing negotiated PvP state.
    #[cfg(feature = "live-ui")]
    let offline = preview.is_some() && play.view.preference_character().is_none();
    #[cfg(not(feature = "live-ui"))]
    let offline = false;
    for (entity, mut action, mut border, mut node, checked, image, art) in &mut controls {
        action.generation = generation;
        let (selected, shown) = match action.command {
            Command::Fight(mode) => (combat.is_some_and(|c| c.modes.fight_mode == mode), true),
            Command::Chase(mode) => (combat.is_some_and(|c| c.modes.chase == mode), true),
            Command::ToggleExpert => (false, offline || expert.is_some()),
            Command::Secure(_) | Command::Expert(_) => match expert {
                Some(state) => {
                    let controls = battle::pvp_controls(state);
                    let index = match action.command {
                        Command::Expert(mode) => usize::from(mode) + 1,
                        _ => 0,
                    };
                    if index == 0 {
                        action.command = controls[0].0;
                    }
                    (controls.get(index).is_some_and(|control| control.2), true)
                }
                None => (false, offline),
            },
            _ => (false, true),
        };
        if selected != checked {
            if selected {
                commands.entity(entity).try_insert(bevy::ui::Checked);
            } else {
                commands.entity(entity).remove::<bevy::ui::Checked>();
            }
        }
        // A button with a picture of its own for the pressed state needs no frame.
        let framed = selected && !(art && image.is_some_and(|image| image.rect.is_some()));
        if art {
            let width = UiRect::all(px(if framed { 1. } else { 0. }));
            if node.border != width {
                node.border = width;
            }
        }
        let next = BorderColor::all(if framed {
            Color::srgb_u8(230, 230, 230)
        } else {
            Color::NONE
        });
        if *border != next {
            *border = next;
        }
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (entity, mut action, disabled) in &mut actions {
        if matches!(action.command, Command::Analyser(_)) {
            action.generation = generation;
            let blocked = blocked || analyser_blocked;
            if blocked && !disabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            }
            if !blocked && disabled {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
        }
    }
}
/// The combined status line: custom hotkeys, item movement, the HUD status, audio, the
/// movement keys and movement feedback.
pub fn status_line(play: &crate::bevy_shell::owner::ActivePlay, audio: Option<&str>) -> String {
    let settings = play.view.preferences().audio;
    let audio = format!(
        "Audio {}%{} ({})",
        settings.master_volume,
        if settings.muted { " muted" } else { "" },
        audio.unwrap_or("ready")
    );
    let status = lfmt!(
        "{movement} — {} — {audio} — Ctrl+arrows: Turn; Ctrl+F: Follow; Esc: Stop — {}",
        play.view.hud_status(),
        play.link.movement_feedback().unwrap_or(""),
        movement = play.link.item_movement_status(),
        audio = audio
    );
    format!("{} — {status}", play.link.custom_hotkey_status())
}
#[cfg(any(test, feature = "test-support"))]
pub fn install_blessings_for_test(app: &mut App) {
    app.init_resource::<EquipmentWidget>();
    blessings::spawn(app);
}

#[derive(Component)]
pub struct VipNameLabel {
    pub group: Option<u8>,
    pub generation: u64,
    pub entry: u64,
}
#[derive(Component)]
pub struct VipMetadata {
    pub generation: u64,
    pub entry: u64,
    pub description: bool,
}
fn vip_icon_text(icon: Option<u8>) -> &'static str {
    const ICONS: [&str; 11] = ["", "♥", "☠", "ϟ", "⊕", "★", "$", "▲", "×", "✓", "●"];
    icon.and_then(|index| ICONS.get(usize::from(index)).copied())
        .unwrap_or("")
}
