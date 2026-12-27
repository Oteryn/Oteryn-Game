//! The Battle List widget (BattleList.qml): a row of 20x20 filter buttons, a menu with the saved lists and
//! the list editor (which holds the sort order), and 20 px creature rows on a 25 px pitch. Live rows retain both the admitted session and target generation.
#[path = "battle/filter_icon.rs"]
mod filter_icon;
#[path = "battle/glyphs.rs"]
mod glyphs;
#[path = "battle/live_status.rs"]
pub(super) mod live_status;
#[path = "battle/marks.rs"]
pub(super) mod marks;
#[path = "battle/portrait.rs"]
pub(super) mod portrait;
#[path = "battle/row_widget.rs"]
mod row_widget;
#[derive(Component)]
pub(super) struct RowCaption(EntityRef);
use super::super::hud_panes::BattleHeader;
use super::*;
use crate::play::feature_0017_attack::view::{BattleListPreferences, GuildFilter};
use oteryn_client_ui::localization::{self, Language};
use oteryn_session::WorldSpatialEntity;
use std::borrow::Cow;

fn battle_label(source: &'static str) -> &'static str {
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
        "Show filters" => "Pokaż filtry",
        "Hide filters" => "Ukryj filtry",
        "Next target" => "Następny cel",
        "Previous target" => "Poprzedni cel",
        "Edit Lists…" => "Edytuj listy…",
        _ => localization::tr(source),
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    show_monk: bool,
    language: Language,
    generation: Option<u64>,
    rows: Vec<WorldSpatialEntity>,
    group_lengths: Vec<usize>,
    live_status: (bool, bool),
    active: usize,
    lists: Vec<BattleListPreferences>,
    menu: bool,
    entries: Vec<(RowKey, Entity)>,
}
/// Everything a row bakes in at spawn. An unchanged row is kept across rebuilds, so a click
/// or keyboard focus on it survives creatures entering, leaving and reordering.
#[derive(PartialEq)]
struct RowKey {
    generation: u64,
    group: usize,
    target: EntityRef,
    kind: oteryn_session::EntityKind,
    name: String,
    live_status: (bool, bool),
}
/// Whether the battle list menu is open.
#[derive(Resource, Default)]
pub(super) struct Menu(pub bool);
/// Quick filters in the battle header. The list editor holds the full filter set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Filter {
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
struct FilterSpec {
    id: &'static str,
    filter: Filter,
    icon: &'static str,
    abbreviation: &'static str,
    label: &'static str,
}

fn battle_filters(clicks: Option<&[(&str, &str)]>) -> [FilterSpec; 12] {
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

fn hidden(filter: Filter, list: &BattleListPreferences) -> bool {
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

/// The size of a filter button and of the creature icon.
use crate::bevy_shell::game_ui::otui;
const FILTER: f32 = otui::FILTER_CELL;
const CREATURE_ICON: f32 = 18.;
// OTUI CreatureButton reserves a 20px portrait and a 5px spacer before the bar.
const ROW_HEIGHT: f32 = CREATURE_ICON + 2.;
const BAR_LEFT: f32 = ROW_HEIGHT + 5.;

#[derive(Component)]
pub(super) struct FilterButton(&'static str);

fn filter_edge(checked: bool, hover: bool, pressed: bool) -> BorderColor {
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
pub(super) struct HealthFill(EntityRef);
#[derive(Component)]
pub(super) struct TargetFrame(EntityRef);
#[derive(Component)]
pub(super) struct Feedback;
fn keyboard(
    mut event: On<bevy::input_focus::FocusedInput<bevy::input::keyboard::KeyboardInput>>,
    disabled: Query<Has<InteractionDisabled>>,
    mut commands: Commands,
) {
    if disabled
        .get(event.focused_entity)
        .is_ok_and(|disabled| !disabled)
        && !event.input.repeat
        && event.input.state == bevy::input::ButtonState::Pressed
        && matches!(event.input.key_code, KeyCode::Enter | KeyCode::Space)
    {
        event.propagate(false);
        commands.trigger(Activate {
            entity: event.focused_entity,
        });
    }
}
#[derive(Component, Default)]
pub(super) struct Chord {
    held: [bool; 2],
    chord: bool,
    suppress: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowRelease {
    Ignore,
    Look,
    Menu,
    Activate,
}

impl Chord {
    fn release_action(&mut self, index: usize, swapped: bool, shift: bool) -> RowRelease {
        // Generated from OTClient 4.2 game_battle/battle.lua. Index bits are
        // logical right, Shift, simultaneous buttons, cancelNextRelease.
        const RELEASES: &[u8; 16] =
            include_bytes!("../../../../build_support/otclient/battle/release.table");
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
fn name(row: &WorldSpatialEntity) -> String {
    row.display_name
        .as_ref()
        .and_then(|name| name.as_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{:?}", row.kind))
}
// Separate ECS queries update retained controls without rebuilding them on health packets.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    regions: Res<super::super::GameRegions>,
    (skins, icons, images): (
        Res<Skins>,
        Option<Res<super::super::art::LocalIcons>>,
        Option<Res<Assets<Image>>>,
    ),
    menu: Res<Menu>,
    mut shown: Local<Snapshot>,
    actions: Query<(Entity, &HudAction, Has<InteractionDisabled>)>,
    mut health: Query<(&HealthFill, &mut Node, &mut BackgroundColor)>,
    mut feedback: Query<&mut Text, With<Feedback>>,
    mut frames: Query<(&TargetFrame, &mut BorderColor)>,
    mut filter_buttons: Query<
        (
            &bevy::picking::hover::Hovered,
            Has<bevy::ui::Pressed>,
            Has<bevy::ui::Checked>,
            &mut BorderColor,
        ),
        (With<FilterButton>, Without<TargetFrame>),
    >,
    children: Query<&Children>,
    header: Query<(Entity, &BattleHeader, Option<&HudAction>)>,
    pinned: Query<Entity, With<super::super::hud_panes::BattleFilterHost>>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
) {
    let Some(play) = &owner.play else {
        if shown.generation.take().is_some() {
            shown.entries.clear();
            commands.entity(regions.battle).despawn_children();
            for host in &pinned {
                commands.entity(host).despawn_children();
            }
        }
        return;
    };
    let generation = owner.generation();
    for (entity, marker, previous) in &header {
        if previous.is_none_or(|action| action.generation != generation) {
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
    let follow = actor.follow_target();
    let live_status = (player_status, actor.selected);
    let pvp = play.link.pvp_expert_panel();
    let active = play.link.active_battle_list();
    let groups: Vec<_> = (0..owner.settings.preferences.battle_lists.len())
        .map(|index| play.link.filtered_battle_rows(index))
        .collect();
    let lengths: Vec<_> = groups.iter().map(Vec::len).collect();
    let rows: Vec<_> = groups.iter().flatten().copied().collect();
    let modal = owner.modal_active() || play.view.gameplay_input_blocked(&play.link);
    let lists = owner.settings.preferences.battle_lists.clone();
    let blocked = panel.shutdown || modal;
    let combat_busy = panel.pending || pvp.pending || panel.combat.is_none();
    let stop_disabled = blocked || panel.pending || panel.combat.is_none();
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
                blocked || combat_busy || !pvp.selected || pvp.confirmed.is_none()
            }
            _ => continue,
        };
        if disabled && !was_disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        } else if !disabled && was_disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    let by_entity = rows
        .iter()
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
    for (frame, mut border) in &mut frames {
        let selected = panel
            .combat
            .is_some_and(|combat| combat.target == Some(frame.0));
        let next = BorderColor::all(if selected {
            Color::srgb_u8(220, 40, 40)
        } else if follow == Some(frame.0) {
            Color::srgb_u8(30, 188, 68)
        } else {
            Color::NONE
        });
        if *border != next {
            *border = next;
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
    let mut feedback_text = match (combat_feedback, pvp_feedback) {
        (line, "") | ("", line) => Cow::Borrowed(line),
        (combat, expert) => Cow::Owned(format!("{combat}\n{expert}")),
    };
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
    let same_rows = shown.rows.len() == rows.len()
        && shown.rows.iter().zip(&rows).all(|(old, new)| {
            old.entity == new.entity && old.display_name == new.display_name && old.kind == new.kind
        });
    let language = localization::current();
    // The offline fixture has no negotiated GameVocationMonk feature.
    // Keep all supported actions in connected sessions.
    #[cfg(feature = "live-ui")]
    let show_monk = preview.is_none();
    #[cfg(not(feature = "live-ui"))]
    let show_monk = true;
    if shown.generation == Some(generation)
        && shown.show_monk == show_monk
        && shown.language == language
        && shown.group_lengths == lengths
        && shown.live_status == live_status
        && same_rows
        && shown.active == active
        && shown.lists == lists
        && shown.menu == menu.0
    {
        return;
    }
    let keys: Vec<Vec<RowKey>> = groups
        .iter()
        .enumerate()
        .map(|(group, rows)| {
            rows.iter()
                .map(|row| RowKey {
                    generation,
                    group,
                    target: row.entity,
                    kind: row.kind,
                    name: name(row),
                    live_status,
                })
                .collect()
        })
        .collect();
    let mut previous = std::mem::take(&mut shown.entries);
    previous.retain(|(key, _)| keys.iter().flatten().any(|next| next == key));
    for child in children.get(regions.battle).into_iter().flatten().copied() {
        if previous.iter().all(|(_, entry)| *entry != child) {
            commands.entity(child).despawn();
        }
    }
    // The region's children, in display order.
    let mut order = Vec::new();
    let current = lists.get(active);
    let docked = !header.is_empty();
    let compact = docked && current.is_some_and(|list| list.filters_collapsed);
    let filters = commands
        .spawn(Node {
            width: percent(100.),
            display: if compact {
                Display::None
            } else {
                Display::Flex
            },
            min_height: px(if docked { otui::FILTER_H } else { FILTER }),
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(otui::FILTER_GAP),
            ..default()
        })
        .id();
    if docked {
        commands
            .entity(filters)
            .try_insert(Name::new("battle.filters"))
            .try_insert(BorderColor {
                bottom: Color::srgb_u8(99, 99, 99),
                ..default()
            })
            .entry::<Node>()
            .and_modify(|mut node| {
                node.margin.top = px((otui::FILTER_TOP - super::super::hud_panes::HEADER).max(0.));
                node.min_height = px(otui::FILTER_H + otui::FILTER_SEPARATOR);
                // Both OTUI bottom-to-top anchors share a pixel with the previous box.
                node.height =
                    px(otui::FILTER_H + otui::FILTER_SPACER + otui::FILTER_SEPARATOR - 2.);
                node.border.bottom = px(1.);
                node.flex_shrink = 1.;
            });
    }
    if docked {
        commands.entity(filters).with_child((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                bottom: px(0.),
                height: px((otui::FILTER_SEPARATOR - 1.).max(0.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(39, 39, 39)),
        ));
    }
    if let Ok(host) = pinned.single() {
        commands.entity(host).despawn_children().add_child(filters);
    } else {
        order.push(filters);
    }
    // Six 20 px cells and five 2 px gaps. Standalone lists also need a menu button.
    let [first_row, second_row] = [(); 2].map(|()| {
        let row = commands
            .spawn(Node {
                width: if docked {
                    px(otui::FILTER_W)
                } else {
                    percent(100.)
                },
                column_gap: px(otui::FILTER_GAP),
                ..default()
            })
            .id();
        commands.entity(filters).add_child(row);
        row
    });
    if docked {
        for row in [first_row, second_row] {
            commands
                .entity(row)
                .try_insert(Name::new("battle.filters.row"));
        }
    }
    let buttons = battle_filters(otui::BATTLE_CLICKS)
        .into_iter()
        .filter(|spec| show_monk || spec.id != "hideMonks")
        .map(|spec| {
            (
                Command::BattleFilter(spec.filter),
                spec.icon,
                current.is_some_and(|list| hidden(spec.filter, list)),
                Some((spec.abbreviation, spec.label)),
            )
        });
    let menu_slot = (Command::BattleMenu, "battle-sort", menu.0, None);
    for (position, (command, key, on, caption)) in buttons.chain([menu_slot]).enumerate() {
        if docked && matches!(command, Command::BattleMenu) {
            continue;
        }
        if matches!(command, Command::BattleFilter(_))
            && current.is_some_and(|list| list.filters_collapsed)
        {
            continue;
        }
        let size = Vec2::splat(FILTER);
        let native = icons
            .as_deref()
            .and_then(|icons| icons.get(key))
            .filter(|(_, mode)| *mode == 0 && caption.is_some())
            .and_then(|(handle, _)| Some((handle, images.as_deref()?.get(handle)?.size())));
        let slot = if let Some((handle, dimensions)) = native {
            filter_icon::spawn(&mut commands, key, handle, dimensions, FILTER)
        } else if let Some((fallback, _)) = caption {
            super::super::art::spawn(&mut commands, &skins.font, key, fallback, size)
        } else {
            super::super::art::fixed(&mut commands, &skins.font, key, size)
        };
        let tooltip = battle_label(caption.map_or("Battle list menu", |(_, label)| label));
        commands.entity(slot).try_insert((
            HudAction {
                generation,
                command,
            },
            bevy::ui_widgets::Button,
            FilterButton(tooltip),
            bevy::picking::hover::Hovered::default(),
            filter_edge(on, false, false),
        ));
        if on {
            commands.entity(slot).try_insert(bevy::ui::Checked);
        }
        commands
            .entity(slot)
            .try_insert(bevy::input_focus::tab_navigation::TabIndex(0))
            .entry::<bevy::a11y::AccessibilityNode>()
            .and_modify(move |mut node| node.set_label(tooltip));
        let menu_button = matches!(command, Command::BattleMenu);
        commands
            .entity(slot)
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.border = UiRect::all(px(1.));
                if menu_button {
                    node.margin = UiRect::left(Val::Auto);
                }
            });
        if docked && !menu_button {
            commands
                .entity(slot)
                .try_insert(Name::new("battle.filters.button"));
        }
        let second = !menu_button && position >= 6;
        commands
            .entity(if second { second_row } else { first_row })
            .add_child(slot);
    }
    if menu.0 {
        let entries = commands
            .spawn((
                Name::new("Battle list menu"),
                source::frame(skins.frame.clone(), [4.; 4]),
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(3.)),
                    row_gap: px(1.),
                    ..default()
                },
            ))
            .id();
        order.push(entries);
        let mut items: Vec<(Command, String)> = lists
            .iter()
            .enumerate()
            .map(|(index, list)| {
                let mark = if index == active { "• " } else { "" };
                (Command::BattleList(index), format!("{mark}{}", list.name))
            })
            .collect();
        let toggle = if current.is_some_and(|list| list.filters_collapsed) {
            "Show filters"
        } else {
            "Hide filters"
        };
        items.push((Command::BattleToggleFilters, battle_label(toggle).into()));
        items.push((
            Command::BattleCycle(false),
            battle_label("Next target").into(),
        ));
        items.push((
            Command::BattleCycle(true),
            battle_label("Previous target").into(),
        ));
        items.push((
            Command::BattleListEditor,
            battle_label("Edit Lists…").to_owned(),
        ));
        for (command, caption) in items {
            let entry = button(&mut commands, &skins, generation, command, &caption, 156.);
            commands.entity(entries).add_child(entry);
        }
    }
    for (index, (group, keys)) in groups.iter().zip(keys).enumerate() {
        if groups.len() > 1 {
            let header = button(
                &mut commands,
                &skins,
                generation,
                Command::BattleList(index),
                &lists[index].name,
                156.,
            );
            order.push(header);
        }
        for (row, key) in group.iter().zip(keys) {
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
                        regions.battle,
                    )
                });
            order.push(entry);
            shown.entries.push((key, entry));
        }
    }
    let label = commands
        .spawn((
            Feedback,
            source::text(
                feedback_text.into_owned(),
                source::font(skins.font.clone(), false),
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    order.push(label);
    commands.entity(regions.battle).replace_children(&order);
    shown.show_monk = show_monk;
    shown.language = language;
    shown.generation = Some(generation);
    shown.group_lengths = lengths;
    shown.live_status = live_status;
    shown.rows = rows;
    shown.active = active;
    shown.lists = lists;
    shown.menu = menu.0;
}

pub(super) fn pvp_controls(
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

pub(super) fn request_pvp(link: &crate::play::PlayLink, secure: Option<bool>, expert: Option<u8>) {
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
    let cancel_target = if secure == Some(true) && !state.modes.secure {
        link.battle_panel().combat.and_then(|combat| combat.target)
    } else {
        None
    };
    link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
    if let Some(target) = cancel_target {
        // The target may have changed between the click and the mode request.
        link.request_context_combat(target, true);
    }
}

#[cfg(test)]
mod combat_tests {
    use super::*;
    #[test]
    fn lua_battle_click_respects_shift_and_swapped_buttons() {
        for swapped in [false, true] {
            let primary = usize::from(swapped);
            let secondary = 1 - primary;
            let mut row = Chord::default();
            assert_eq!(
                row.release_action(primary, swapped, false),
                RowRelease::Activate
            );
            assert_eq!(row.release_action(primary, swapped, true), RowRelease::Look);
            for shift in [false, true] {
                assert_eq!(
                    row.release_action(secondary, swapped, shift),
                    RowRelease::Menu
                );
            }
        }
    }

    #[test]
    fn lua_battle_chord_looks_once_and_suppresses_only_the_other_release() {
        for first in [0, 1] {
            for shift in [false, true] {
                let mut row = Chord {
                    held: [true; 2],
                    chord: true,
                    suppress: false,
                };
                assert_eq!(row.release_action(first, false, shift), RowRelease::Look);
                assert!(row.suppress);
                assert_eq!(
                    row.release_action(1 - first, false, shift),
                    RowRelease::Ignore
                );
                assert_eq!(row.held, [false; 2]);
                assert!(!row.suppress);
                assert_eq!(row.release_action(0, false, false), RowRelease::Activate);
            }
        }
    }

    #[test]
    fn otui_reorders_filter_actions_with_their_icons_across_rows() {
        let defaults = battle_filters(None);
        let mut clicks = defaults.map(|spec| (spec.id, "Filter"));
        clicks.swap(0, 9);
        clicks.swap(4, 11);
        let imported = battle_filters(Some(&clicks));
        assert_eq!(imported[0].filter, Filter::NonSkull);
        assert_eq!(imported[0].icon, "battle-filter-non-skull");
        assert_eq!(imported[9].filter, Filter::Players);
        assert_eq!(imported[4].filter, Filter::Guild);
        assert_eq!(imported[11].filter, Filter::Vocation(1));
        let list = BattleListPreferences {
            hide_non_skull: true,
            ..Default::default()
        };
        assert!(hidden(imported[0].filter, &list));
        assert!(!hidden(imported[9].filter, &list));
    }

    #[test]
    fn invalid_battle_clicks_fall_back_to_the_entire_default_grid() {
        let defaults = battle_filters(None);
        let mut clicks = defaults.map(|spec| (spec.id, "Filter"));
        clicks.reverse();
        assert_eq!(battle_filters(Some(&clicks[..11])), defaults);
        let mut extra = clicks.to_vec();
        extra.push(clicks[0]);
        assert_eq!(battle_filters(Some(&extra)), defaults);
        for bad in [clicks[0], ("unknown", "Filter"), ("hidePlayers", "Attack")] {
            clicks[11] = bad;
            assert_eq!(battle_filters(Some(&clicks)), defaults);
        }
    }

    #[test]
    fn filter_and_menu_labels_follow_the_active_language() {
        for (en, pl) in [
            ("Hide players", "Ukryj graczy"),
            ("Hide knights", "Ukryj rycerzy"),
            ("Hide NPCs", "Ukryj NPC"),
            ("Hide party members", "Ukryj członków drużyny"),
            ("Next target", "Następny cel"),
            ("Edit Lists…", "Edytuj listy…"),
        ] {
            assert_eq!(
                localization::with_language(Language::Pl, || battle_label(en)),
                pl
            );
            assert_eq!(
                localization::with_language(Language::En, || battle_label(en)),
                en
            );
        }
    }

    #[test]
    fn battle_header_exposes_hover_help_for_all_twelve_filters()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut app, _, _) = super::super::tests::app()?;
        let world = app.world_mut();
        let hints = world
            .query::<(&HudAction, &FilterButton, &bevy::picking::hover::Hovered)>()
            .iter(world)
            .filter_map(|(action, button, _)| {
                matches!(action.command, Command::BattleFilter(_)).then_some(button.0)
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(hints.len(), 12);
        assert!(hints.contains(battle_label("Hide players")));
        assert!(hints.contains(battle_label("Hide monsters")));
        Ok(())
    }

    #[test]
    fn combat_hud_rejects_pvp_changes_without_negotiated_state() {
        let (link, mut incoming, _outbox) = crate::play::play_channel();
        request_pvp(&link, Some(false), None);
        request_pvp(&link, None, Some(3));
        assert!(incoming.try_recv().is_err());
        assert!(!link.pvp_expert_panel().pending);
    }
    #[test]
    fn secure_toggle_and_all_expert_modes_follow_confirmed_state() {
        use oteryn_client_runtime::pvp_expert::{ExpertFightModes, ExpertMode, attack::FightModes};
        for expert in [
            ExpertMode::Dove,
            ExpertMode::WhiteHand,
            ExpertMode::YellowHand,
            ExpertMode::RedFist,
        ] {
            for secure in [false, true] {
                let controls = pvp_controls(ExpertFightModes {
                    modes: FightModes {
                        fight_mode: FightMode::Balanced,
                        chase: ChaseMode::Stand,
                        secure,
                    },
                    expert,
                });
                assert!(matches!(controls[0].0, Command::Secure(value) if value != secure));
                assert_eq!(controls[0].2, secure);
                assert_eq!(controls[1..].iter().filter(|control| control.2).count(), 1);
                assert!(
                    matches!(controls[expert as usize + 1].0, Command::Expert(value) if value == expert as u8)
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../features/0017-attack/tests/bevy_health.rs"]
mod tests;

#[cfg(test)]
#[path = "battle/live_state_tests.rs"]
pub(in crate::bevy_shell::game_ui) mod live_state_tests;

#[cfg(test)]
#[path = "../../../features/0087-pvp-expert/tests/bevy_feedback.rs"]
mod pvp_feedback_tests;

#[cfg(test)]
#[path = "battle/marks_tests.rs"]
mod marks_tests;
