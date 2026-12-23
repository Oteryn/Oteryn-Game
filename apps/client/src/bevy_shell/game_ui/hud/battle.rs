//! The Battle List widget (BattleList.qml): a row of 20x20 filter buttons, a menu with the saved lists and
//! the list editor (which holds the sort order), and 22 px creature rows. Live rows retain both the admitted session and target generation.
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
use super::*;
use crate::play::feature_0017_attack::view::{BattleListPreferences, GuildFilter};
use oteryn_session::WorldSpatialEntity;
use std::borrow::Cow;
#[derive(Default)]
pub(super) struct Snapshot {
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
/// The size of a filter button and of the creature icon.
const FILTER: f32 = 20.;
const CREATURE_ICON: f32 = 18.;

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
struct Chord {
    held: [bool; 2],
    chord: bool,
    suppress: bool,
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
    let primary = if swapped {
        PointerButton::Secondary
    } else {
        PointerButton::Primary
    };
    let shift = keys
        .as_ref()
        .is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    let index = match event.button {
        PointerButton::Primary => 0,
        PointerButton::Secondary => 1,
        _ => return,
    };
    let mut chord = false;
    if let Ok(mut state) = chords.get_mut(event.entity) {
        state.held[index] = false;
        if state.suppress {
            *state = Chord::default();
            return;
        }
        chord |= state.chord;
        if chord {
            state.suppress = true;
        }
    }
    if event.button == primary && !shift && !chord {
        commands.trigger(Activate {
            entity: event.entity,
        });
        return;
    }
    if !matches!(
        event.button,
        PointerButton::Primary | PointerButton::Secondary
    ) {
        return;
    }
    if event.button != primary && !chord {
        owner.request_creature_context(target);
        return;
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
    skins: Res<Skins>,
    menu: Res<Menu>,
    mut shown: Local<Snapshot>,
    actions: Query<(Entity, &HudAction, Has<InteractionDisabled>)>,
    mut health: Query<(&HealthFill, &mut Node, &mut BackgroundColor)>,
    mut feedback: Query<&mut Text, With<Feedback>>,
    mut frames: Query<(&TargetFrame, &mut BorderColor)>,
    children: Query<&Children>,
) {
    let Some(play) = &owner.play else {
        if shown.generation.take().is_some() {
            shown.entries.clear();
            commands.entity(regions.battle).despawn_children();
        }
        return;
    };
    let generation = owner.generation();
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
    let row_disabled = blocked || combat_busy && !play.link.use_with_armed();
    for (entity, action, was_disabled) in &actions {
        let disabled = match action.command {
            Command::Attack(_) => row_disabled,
            Command::Stop | Command::Fight(_) | Command::Chase(_) => blocked || combat_busy,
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
    if shown.generation == Some(generation)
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
    let filters = commands
        .spawn(Node {
            width: percent(100.),
            min_height: px(FILTER),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(1.),
            ..default()
        })
        .id();
    order.push(filters);
    // The reference client's two rows: players, vocations and summons, then the creature and
    // membership filters. The menu button ends the first row.
    let [first_row, second_row] = [(); 2].map(|()| {
        let row = commands
            .spawn(Node {
                width: percent(100.),
                column_gap: px(1.),
                ..default()
            })
            .id();
        commands.entity(filters).add_child(row);
        row
    });
    let vocation_filter = |family, key, abbreviation, label| {
        (
            Command::BattleFilter(Filter::Vocation(family)),
            key,
            current.is_some_and(|list| list.hidden_vocations.contains(&family)),
            Some((abbreviation, label)),
        )
    };
    for (command, key, on, caption) in [
        (
            Command::BattleFilter(Filter::Players),
            "battle-filter-players",
            current.is_some_and(|list| list.players),
            None,
        ),
        vocation_filter(4, "battle-filter-knight", "K", "Hide knights"),
        vocation_filter(3, "battle-filter-paladin", "P", "Hide paladins"),
        vocation_filter(2, "battle-filter-druid", "D", "Hide druids"),
        vocation_filter(1, "battle-filter-sorcerer", "S", "Hide sorcerers"),
        vocation_filter(5, "battle-filter-monk", "M", "Hide monks"),
        (
            Command::BattleFilter(Filter::Summons),
            "battle-filter-summons",
            current.is_some_and(|list| list.hide_summons),
            Some((tr!("Summon filter abbreviation"), tr!("Hide summons"))),
        ),
        (
            Command::BattleFilter(Filter::Npcs),
            "battle-filter-npcs",
            current.is_some_and(|list| list.hide_npcs),
            Some((tr!("NPC filter abbreviation"), tr!("Hide NPCs"))),
        ),
        (
            Command::BattleFilter(Filter::Monsters),
            "battle-filter-monsters",
            current.is_some_and(|list| list.creatures),
            None,
        ),
        (
            Command::BattleFilter(Filter::NonSkull),
            "battle-filter-non-skull",
            current.is_some_and(|list| list.hide_non_skull),
            Some((
                tr!("Non-skull filter abbreviation"),
                tr!("Hide non-skulled players"),
            )),
        ),
        (
            Command::BattleFilter(Filter::Party),
            "battle-filter-party",
            current.is_some_and(|list| list.hide_party),
            Some((tr!("Party filter abbreviation"), tr!("Hide party members"))),
        ),
        (
            Command::BattleFilter(Filter::Guild),
            "battle-filter-guild",
            current.is_some_and(|list| list.guild == GuildFilter::OutsideGuild),
            Some((tr!("Guild filter abbreviation"), tr!("Hide guild members"))),
        ),
        (Command::BattleMenu, "battle-sort", menu.0, None),
    ] {
        if matches!(command, Command::BattleFilter(_))
            && current.is_some_and(|list| list.filters_collapsed)
        {
            continue;
        }
        let size = Vec2::splat(FILTER);
        let slot = if let Some((fallback, _)) = caption {
            super::super::art::spawn(&mut commands, &skins.font, key, fallback, size)
        } else {
            super::super::art::fixed(&mut commands, &skins.font, key, size)
        };
        commands.entity(slot).try_insert((
            HudAction {
                generation,
                command,
            },
            bevy::ui_widgets::Button,
            BorderColor::all(if on {
                Color::srgb_u8(230, 230, 230)
            } else {
                Color::NONE
            }),
        ));
        if let Some((_, label)) = caption {
            commands
                .entity(slot)
                .try_insert(bevy::input_focus::tab_navigation::TabIndex(0))
                .entry::<bevy::a11y::AccessibilityNode>()
                .and_modify(move |mut node| node.set_label(label));
        }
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
        let second = matches!(
            command,
            Command::BattleFilter(
                Filter::Npcs | Filter::Monsters | Filter::NonSkull | Filter::Party | Filter::Guild
            )
        );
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
        items.push((Command::BattleToggleFilters, toggle.into()));
        items.push((Command::BattleCycle(false), "Next target".into()));
        items.push((Command::BattleCycle(true), "Previous target".into()));
        items.push((Command::BattleListEditor, "Edit Lists…".to_owned()));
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
                        row_disabled,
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
    link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
}

#[cfg(test)]
mod combat_tests {
    use super::*;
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
