//! The Battle List widget (BattleList.qml): a row of 20x20 filter buttons, a menu with the sort orders and
//! the list editor, and 20 px creature rows on a 25 px pitch. Live rows retain both the admitted session and target generation.
#[path = "battle/filter_icon.rs"]
mod filter_icon;
#[path = "battle/filters.rs"]
mod filters;
#[path = "battle/glyphs.rs"]
pub mod glyphs;
pub(in crate::bevy_shell::game_ui) use glyphs::Glyphs;
#[path = "battle/live_status.rs"]
pub(super) mod live_status;
#[path = "battle/marks.rs"]
pub mod marks;
#[path = "battle/menu.rs"]
pub mod menu;
#[path = "battle/portrait.rs"]
pub mod portrait;
#[path = "battle/row_widget.rs"]
pub mod row_widget;
#[derive(Component)]
pub struct RowCaption(pub EntityRef);
use super::super::hud_panes::{BattleFilterHost, BattleHeader, BattlePage, OfList};
use super::*;
use crate::play::feature_0017_attack::view::{BattleListPreferences, GuildFilter};
use oteryn_client_ui::localization::{self, Language};
use oteryn_session::WorldSpatialEntity;
use std::borrow::Cow;

pub fn battle_label(source: &'static str) -> &'static str {
    if localization::current() != Language::Pl {
        return localization::tr(source);
    }
    match source {
        "Hide players" => "Ukryj graczy",
        "Hide knights" => "Ukryj rycerzy",
        "Hide paladins" => "Ukryj paladynów",
        "Hide druids" => "Ukryj druidów",
        "Hide sorcerers" => "Ukryj magów",
        "Hide monks" => "Ukryj mnichów",
        "Hide monsters" => "Ukryj potwory",
        "Battle list menu" => "Menu listy walki",
        _ => localization::tr(source),
    }
}

/// What the battle lists were last drawn from.
#[derive(Default)]
pub struct Snapshot {
    /// What all lists share: the session, the monk filter, the language and the live status.
    shared: Option<(u64, bool, Language, (bool, bool))>,
    drawn: Vec<Drawn>,
}
/// One list as it stands in its window.
struct Drawn {
    index: usize,
    /// The node that holds its rows.
    page: Entity,
    rows: Vec<WorldSpatialEntity>,
    list: BattleListPreferences,
    entries: Vec<(RowKey, Entity)>,
}
impl Drawn {
    fn shows(&self, list: &BattleListPreferences, rows: &[WorldSpatialEntity]) -> bool {
        self.list == *list
            && self.rows.len() == rows.len()
            && self.rows.iter().zip(rows).all(|(old, new)| {
                old.entity == new.entity && name(old) == name(new) && old.kind == new.kind
            })
    }
}
/// Everything a row bakes in at spawn. An unchanged row is kept across rebuilds, so a click
/// or keyboard focus on it survives creatures entering, leaving and reordering.
#[derive(PartialEq)]
struct RowKey {
    generation: u64,
    target: EntityRef,
    kind: oteryn_session::EntityKind,
    name: String,
    live_status: (bool, bool),
}
/// Quick filters in the battle header. The list editor holds the full filter set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Players,
    Monsters,
    Npcs,
    NonSkull,
    Party,
    Guild,
    Summons,
    Vocation(u8),
}
// OTClient routes each click through onFilterButtonClick: a checked filter hides
// its category. Keep the ID, action and icon together when the OTUI reorders cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FilterSpec {
    pub id: &'static str,
    pub filter: Filter,
    pub icon: &'static str,
    abbreviation: &'static str,
    pub label: &'static str,
}

pub fn battle_filters(clicks: Option<&[(&str, &str)]>) -> [FilterSpec; 12] {
    let spec = |id, filter, icon, abbreviation, label| FilterSpec {
        id,
        filter,
        icon,
        abbreviation,
        label,
    };
    let defaults = [
        spec(
            "hidePlayers",
            Filter::Players,
            "battle-filter-players",
            "P",
            "Hide players",
        ),
        spec(
            "hideKnights",
            Filter::Vocation(4),
            "battle-filter-knight",
            "K",
            "Hide knights",
        ),
        spec(
            "hidePaladins",
            Filter::Vocation(3),
            "battle-filter-paladin",
            "P",
            "Hide paladins",
        ),
        spec(
            "hideDruids",
            Filter::Vocation(2),
            "battle-filter-druid",
            "D",
            "Hide druids",
        ),
        spec(
            "hideSorcerers",
            Filter::Vocation(1),
            "battle-filter-sorcerer",
            "S",
            "Hide sorcerers",
        ),
        spec(
            "hideMonks",
            Filter::Vocation(5),
            "battle-filter-monk",
            "M",
            "Hide monks",
        ),
        spec(
            "hideSummons",
            Filter::Summons,
            "battle-filter-summons",
            tr!("Summon filter abbreviation"),
            "Hide summons",
        ),
        spec(
            "hideNPCs",
            Filter::Npcs,
            "battle-filter-npcs",
            tr!("NPC filter abbreviation"),
            "Hide NPCs",
        ),
        spec(
            "hideMonsters",
            Filter::Monsters,
            "battle-filter-monsters",
            "M",
            "Hide monsters",
        ),
        spec(
            "hideSkulls",
            Filter::NonSkull,
            "battle-filter-non-skull",
            tr!("Non-skull filter abbreviation"),
            "Hide non-skulled players",
        ),
        spec(
            "hideParty",
            Filter::Party,
            "battle-filter-party",
            tr!("Party filter abbreviation"),
            "Hide party members",
        ),
        spec(
            "hideMembersOwnGuild",
            Filter::Guild,
            "battle-filter-guild",
            tr!("Guild filter abbreviation"),
            "Hide guild members",
        ),
    ];
    let Some(entries) = clicks.filter(|entries| entries.len() == defaults.len()) else {
        return defaults;
    };
    let mut ordered = defaults;
    let mut available = defaults.map(Some);
    for (cell, &(id, handler)) in ordered.iter_mut().zip(entries) {
        let Some(spec) = available
            .iter_mut()
            .find(|spec| spec.is_some_and(|s| s.id == id))
            .and_then(Option::take)
            .filter(|_| handler == "Filter")
        else {
            return defaults;
        };
        *cell = spec;
    }
    ordered
}

pub fn hidden(filter: Filter, list: &BattleListPreferences) -> bool {
    match filter {
        Filter::Players => !list.players,
        Filter::Vocation(family) => list.hidden_vocations.contains(&family),
        Filter::Summons => list.hide_summons,
        Filter::Npcs => list.hide_npcs,
        Filter::Monsters => !list.creatures,
        Filter::NonSkull => list.hide_non_skull,
        Filter::Party => list.hide_party,
        Filter::Guild => list.guild == GuildFilter::OutsideGuild,
    }
}

use crate::bevy_shell::{game_ui::otui, ui::sheet};
/// The size of the creature icon.
const CREATURE_ICON: f32 = 18.;
// OTUI CreatureButton reserves a 20px portrait and a 5px spacer before the bar.
const ROW_HEIGHT: f32 = CREATURE_ICON + 2.;
const BAR_LEFT: f32 = ROW_HEIGHT + 5.;

#[derive(Component)]
pub struct FilterButton(pub &'static str);

pub fn filter_edge(checked: bool, hover: bool, pressed: bool) -> BorderColor {
    let light = Color::srgb_u8(109, 109, 107);
    let dark = Color::srgb_u8(45, 45, 44);
    let (a, b) = if pressed || checked {
        (
            dark,
            if hover {
                Color::srgb_u8(197, 183, 151)
            } else {
                Color::srgb_u8(150, 135, 107)
            },
        )
    } else {
        (
            if hover {
                Color::srgb_u8(161, 161, 158)
            } else {
                light
            },
            dark,
        )
    };
    BorderColor {
        top: a,
        left: a,
        bottom: b,
        right: b,
    }
}

#[derive(Component)]
pub struct HealthFill(pub EntityRef);
#[derive(Component)]
pub struct TargetFrame(pub EntityRef);
#[derive(Component)]
pub struct Feedback;
#[derive(Component, Default)]
pub struct Chord {
    pub held: [bool; 2],
    pub chord: bool,
    pub suppress: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRelease {
    Ignore,
    Look,
    Menu,
    Activate,
}

impl Chord {
    pub fn release_action(&mut self, index: usize, swapped: bool, shift: bool) -> RowRelease {
        // Generated from OTClient 4.2 game_battle/battle.lua. Index bits are
        // logical right, Shift, simultaneous buttons, cancelNextRelease.
        const RELEASES: &[u8; 16] = include_bytes!(
            "../../../../../../apps/client/build_support/otclient/battle/release.table"
        );
        let right = (index == 1) ^ swapped;
        let mask = usize::from(right)
            | (usize::from(shift) << 1)
            | (usize::from(self.chord) << 2)
            | (usize::from(self.suppress) << 3);
        let transition = RELEASES[mask];
        self.held[index] = false;
        self.chord = false;
        self.suppress = transition & 4 != 0;
        match transition & 3 {
            1 => RowRelease::Look,
            2 => RowRelease::Menu,
            3 => RowRelease::Activate,
            _ => RowRelease::Ignore,
        }
    }
}

fn press(
    event: On<bevy::picking::events::PointerPress>,
    mut rows: Query<&mut Chord>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
) {
    use bevy::picking::pointer::PointerButton;
    let index = match event.button {
        PointerButton::Primary => 0,
        PointerButton::Secondary => 1,
        _ => return,
    };
    if let Ok(mut state) = rows.get_mut(event.entity) {
        if mouse.as_ref().is_some_and(|mouse| {
            let other = if index == 0 {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            !mouse.pressed(other) && !mouse.just_pressed(other)
        }) {
            *state = Chord::default();
        }
        state.held[index] = true;
        state.chord |= state.held.iter().all(|held| *held);
    }
}
/// A pointer press focuses the row. Without this, a later Space or Enter would attack or fire
/// the armed rune again; Tab focus is not touched.
fn drop_row_focus(row: Entity, focus: Option<ResMut<bevy::input_focus::InputFocus>>) {
    if let Some(mut focus) = focus
        && focus.get() == Some(row)
    {
        focus.clear();
    }
}
fn release(
    event: On<bevy::picking::events::PointerRelease>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
) {
    drop_row_focus(event.entity, focus);
}
fn drag_end(
    event: On<bevy::picking::events::PointerDragEnd>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
) {
    drop_row_focus(event.entity, focus);
}
fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    actions: Query<(&HudAction, Has<InteractionDisabled>)>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut chords: Query<&mut Chord>,
    mut owner: NonSendMut<HostOwner>,
    mut commands: Commands,
) {
    use bevy::picking::pointer::PointerButton;
    let Ok((action, disabled)) = actions.get(event.entity) else {
        return;
    };
    if disabled
        || !guard.allows(event.entity)
        || owner.modal_active()
        || action.generation != owner.generation()
    {
        return;
    }
    let Command::Attack(target) = action.command else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    let shift = keys
        .as_ref()
        .is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    let index = match event.button {
        PointerButton::Primary => 0,
        PointerButton::Secondary => 1,
        _ => return,
    };
    let Ok(mut state) = chords.get_mut(event.entity) else {
        return;
    };
    match state.release_action(index, swapped, shift) {
        RowRelease::Ignore => return,
        RowRelease::Activate => {
            // The HUD checks armed items and the current target at dispatch.
            commands.trigger(Activate {
                entity: event.entity,
            });
            return;
        }
        RowRelease::Menu => {
            owner.request_creature_context(target);
            return;
        }
        RowRelease::Look => {}
    }
    if let Some(menu) = play.view.creature_context(target, &play.link) {
        play.view.world_context_choose(
            &play.link,
            &menu,
            oteryn_client_ui::world_interaction::menu::Action::Look,
        );
    }
}
pub fn name(row: &WorldSpatialEntity) -> String {
    oteryn_client_ui::creature_health_hidden::name(row)
        .map_or_else(|| format!("{:?}", row.kind), str::to_owned)
}
// Separate ECS queries update retained controls without rebuilding them on health packets.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    regions: Res<super::super::GameRegions>,
    (skins, icons, images): (
        Res<Skins>,
        Option<Res<super::super::art::LocalIcons>>,
        Option<Res<Assets<Image>>>,
    ),
    mut shown: Local<Snapshot>,
    actions: Query<(Entity, &HudAction, Has<InteractionDisabled>)>,
    mut health: Query<(&HealthFill, &mut Node, &mut BackgroundColor)>,
    mut feedback: Query<&mut Text, With<Feedback>>,
    mut filter_buttons: Query<
        (
            &bevy::picking::hover::Hovered,
            Has<bevy::ui::Pressed>,
            Has<bevy::ui::Checked>,
            &mut BorderColor,
        ),
        With<FilterButton>,
    >,
    children: Query<&Children>,
    header: Query<(Entity, &BattleHeader, Option<&OfList>, Option<&HudAction>)>,
    (pinned, pages): (Query<(Entity, &BattleFilterHost)>, Query<&BattlePage>),
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
) {
    let Some(play) = &owner.play else {
        if shown.shared.take().is_some() {
            for drawn in shown.drawn.drain(..) {
                commands.entity(drawn.page).despawn_children();
            }
            for (host, _) in &pinned {
                commands.entity(host).despawn_children();
            }
        }
        return;
    };
    let generation = owner.generation();
    let lists = owner.settings.preferences.battle_lists.clone();
    for (entity, marker, list, previous) in &header {
        if list.map_or(0, |list| list.0) >= lists.len() {
            // The window waits for a list.
            if previous.is_some() {
                commands.entity(entity).try_remove::<HudAction>();
            }
        } else if previous.is_none_or(|action| action.generation != generation) {
            let command = match marker {
                BattleHeader::Menu => Command::BattleMenu,
                BattleHeader::Filters => Command::BattleToggleFilters,
            };
            commands.entity(entity).try_insert(HudAction {
                generation,
                command,
            });
        }
    }
    let panel = play.link.battle_panel();
    let (player_status, _) = play.link.player_status_panel();
    let actor = play.link.actor_live_state();
    let live_status = (player_status, actor.selected);
    let pvp = play.link.pvp_expert_panel();
    let groups: Vec<_> = (0..lists.len())
        .map(|index| play.link.filtered_battle_rows(index))
        .collect();
    let modal = owner.modal_active() || play.view.gameplay_input_blocked(&play.link);
    let blocked = panel.shutdown || modal;
    let combat_busy = pvp.pending || panel.combat.is_none();
    let stop_disabled = blocked || panel.combat.is_none();
    let armed = play.link.use_with_armed();
    let row_disabled = |entity| {
        let stopping = panel
            .combat
            .is_some_and(|combat| combat.target == Some(entity));
        blocked || !armed && (stop_disabled || pvp.pending && !stopping)
    };
    for (entity, action, was_disabled) in &actions {
        let disabled = match action.command {
            Command::Attack(entity) => row_disabled(entity),
            Command::Stop => stop_disabled,
            Command::Fight(_) | Command::Chase(_) => blocked || combat_busy,
            Command::Secure(_) | Command::Expert(_) => {
                blocked || combat_busy || panel.pending || !pvp.selected || pvp.confirmed.is_none()
            }
            _ => continue,
        };
        if disabled && !was_disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        } else if !disabled && was_disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    let by_entity = groups
        .iter()
        .flatten()
        .map(|row| (row.entity, row))
        .collect::<std::collections::BTreeMap<_, _>>();
    for (fill, mut node, mut color) in &mut health {
        if let Some(row) = by_entity.get(&fill.0) {
            let percent_health = crate::play::battle_row_health(row);
            let width = percent(f32::from(percent_health.min(100)));
            if node.width != width {
                node.width = width;
            }
            let next =
                crate::bevy_shell::health_circle::health_colour(u32::from(percent_health), 100);
            if color.0 != next {
                color.0 = next;
            }
        }
    }
    for (hover, pressed, checked, mut edge) in &mut filter_buttons {
        edge.set_if_neq(filter_edge(
            checked,
            hover.get() && !modal,
            pressed && !modal,
        ));
    }
    let combat_feedback = panel.feedback.unwrap_or("");
    let pvp_feedback = if pvp.selected {
        pvp.feedback.as_str()
    } else {
        ""
    };
    let mut feedback_text = answers(combat_feedback, pvp_feedback);
    let icon_query_error = play.link.party_icon_query_error();
    let metadata_error = panel
        .metadata
        .error
        .filter(|_| lists.iter().any(BattleListPreferences::needs_metadata));
    for details in [icon_query_error, metadata_error].into_iter().flatten() {
        feedback_text = if feedback_text.is_empty() {
            Cow::Borrowed(details)
        } else {
            Cow::Owned(format!("{feedback_text}\n{details}"))
        };
    }
    for mut text in &mut feedback {
        if text.0 != feedback_text {
            text.0 = feedback_text.to_string();
        }
    }
    let language = localization::current();
    // The offline fixture has no negotiated GameVocationMonk feature.
    // Keep all supported actions in connected sessions.
    #[cfg(feature = "live-ui")]
    let show_monk = preview.is_none();
    #[cfg(not(feature = "live-ui"))]
    let show_monk = true;
    let shared = Some((generation, show_monk, language, live_status));
    let same = shown.shared == shared;
    shown.shared = shared;
    let docked = !header.is_empty();
    let mut drawn = std::mem::take(&mut shown.drawn);
    for (index, (list, rows)) in lists.into_iter().zip(groups).enumerate() {
        let page = pages
            .iter()
            .find(|page| page.list == index)
            .map(|page| page.rows)
            .or((index == 0).then_some(regions.battle));
        let Some(page) = page else { continue };
        let before = drawn
            .iter()
            .position(|drawn| drawn.index == index)
            .map(|at| drawn.swap_remove(at));
        let mut previous = match before {
            Some(before) if same && before.shows(&list, &rows) => {
                shown.drawn.push(before);
                continue;
            }
            before => before.map(|before| before.entries).unwrap_or_default(),
        };
        let keys: Vec<RowKey> = rows
            .iter()
            .map(|row| RowKey {
                generation,
                target: row.entity,
                kind: row.kind,
                name: name(row),
                live_status,
            })
            .collect();
        previous.retain(|(key, _)| keys.contains(key));
        for child in children.get(page).into_iter().flatten().copied() {
            if previous.iter().all(|(_, entry)| *entry != child) {
                commands.entity(child).despawn();
            }
        }
        // The children of the page, in display order.
        let mut order = Vec::new();
        let filters = filters::Panel {
            index,
            list: &list,
            generation,
            show_monk,
            docked,
            skins: &skins,
            icons: icons.as_deref(),
            images: images.as_deref(),
        }
        .spawn(&mut commands);
        if let Some((host, _)) = pinned.iter().find(|(_, host)| host.0 == index) {
            commands.entity(host).despawn_children().add_child(filters);
        } else {
            order.push(filters);
        }
        let mut entries = Vec::with_capacity(keys.len());
        for (row, key) in rows.iter().zip(keys) {
            let entry = previous
                .iter()
                .position(|(old, _)| *old == key)
                .map(|found| previous.swap_remove(found).1)
                .unwrap_or_else(|| {
                    row_widget::spawn(
                        &mut commands,
                        &skins,
                        generation,
                        row,
                        row_disabled(row.entity),
                        &panel,
                        live_status,
                        page,
                    )
                });
            order.push(entry);
            entries.push((key, entry));
        }
        // What the server answered stands below the first list only.
        if index == 0 {
            let label = commands
                .spawn((
                    Feedback,
                    source::text(
                        feedback_text.to_string(),
                        source::font(skins.font.clone(), false),
                    ),
                ))
                .try_insert(TextLayout::default())
                .id();
            order.push(label);
        }
        commands.entity(page).replace_children(&order);
        shown.drawn.push(Drawn {
            index,
            page,
            rows,
            list,
            entries,
        });
    }
    // The lists that are gone leave empty windows, which are hidden.
    for gone in drawn {
        commands.entity(gone.page).despawn_children();
        for (host, _) in pinned.iter().filter(|(_, host)| host.0 == gone.index) {
            commands.entity(host).despawn_children();
        }
    }
}

pub fn pvp_controls(
    state: oteryn_client_runtime::pvp_expert::ExpertFightModes,
) -> [(Command, &'static str, bool); 5] {
    use oteryn_client_runtime::pvp_expert::ExpertMode;
    [
        (
            Command::Secure(!state.modes.secure),
            "Secure attack",
            state.modes.secure,
        ),
        (Command::Expert(0), "Dove", state.expert == ExpertMode::Dove),
        (
            Command::Expert(1),
            "White Hand",
            state.expert == ExpertMode::WhiteHand,
        ),
        (
            Command::Expert(2),
            "Yellow Hand",
            state.expert == ExpertMode::YellowHand,
        ),
        (
            Command::Expert(3),
            "Red Fist",
            state.expert == ExpertMode::RedFist,
        ),
    ]
}

pub fn request_pvp(link: &crate::play::PlayLink, secure: Option<bool>, expert: Option<u8>) {
    let panel = link.pvp_expert_panel();
    let Some(state) = panel.confirmed.filter(|_| panel.selected && !panel.pending) else {
        return;
    };
    for (field, value) in [
        (0, (state.modes.fight_mode as u32).to_string()),
        (1, (state.modes.chase as u32).to_string()),
        (
            2,
            u8::from(secure.unwrap_or(state.modes.secure)).to_string(),
        ),
        (
            3,
            expert
                .map(u32::from)
                .unwrap_or(state.expert as u32)
                .to_string(),
        ),
    ] {
        link.pvp_expert_edit(field, value);
    }
    // Turning secure mode on always ends the attack, whatever its target is.
    let cancel_target = (secure == Some(true) && !state.modes.secure)
        .then(|| link.battle_panel().combat.and_then(|combat| combat.target))
        .flatten();
    link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
    if let Some(target) = cancel_target {
        // The target may have changed between the click and the mode request.
        link.request_context_combat(target, true);
    }
}

/// What the server answered to the combat buttons. The list leaves out the line for a question
/// on its way, which would move the next list twice.
fn answers<'a>(combat: &'a str, expert: &'a str) -> Cow<'a, str> {
    let [combat, expert] = [combat, expert].map(|line| {
        if crate::bevy_shell::game_ui::shared::says_waiting(line) {
            ""
        } else {
            line
        }
    });
    match (combat, expert) {
        (line, "") | ("", line) => Cow::Borrowed(line),
        (combat, expert) => Cow::Owned(format!("{combat}\n{expert}")),
    }
}

#[cfg(test)]
#[test]
fn a_question_on_its_way_adds_no_line_to_the_battle_list() {
    let waiting = oteryn_client_ui::tr!("Waiting for the server");
    assert_eq!(answers(waiting, waiting), "");
    assert_eq!(answers(waiting, "Refused"), "Refused");
    assert_eq!(answers("Refused", "Invalid"), "Refused\nInvalid");
}
