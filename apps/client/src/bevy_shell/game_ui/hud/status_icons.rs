//! The states bar of the status widget: one 9x9 condition icon per active state (Tibia
//! Global StatesBar), read from the admitted play link's confirmed view models.
use super::{HostOwner, Skins, source};
use crate::bevy_shell::hints::Hint;
use crate::play::PlayLink;
use bevy::{picking::hover::Hovered, prelude::*};
use oteryn_client_ui::{actor_live_state::view, condition_status::icon_key};
use std::time::Duration;

// Timer key, localized panel source and compact HUD label.
type TimerLabel = (&'static str, &'static str, &'static str);
static TIMER_LABELS: std::sync::LazyLock<[TimerLabel; 6]> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/presentations/bindings/effect-timers.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid effect timer labels: {error}"))
});

#[derive(Clone, PartialEq, Eq)]
struct Icon {
    key: String,
    label: String,
    count: usize,
    capacity: Option<String>,
    hidden_on_bar: bool,
    cell: Option<u8>,
}
impl Icon {
    fn new(key: &str, label: &str, count: usize) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            count,
            capacity: None,
            hidden_on_bar: false,
            cell: state_cell(key),
        }
    }
}

// Only the rendered labels/counts are retained, never an independent gameplay state.
#[derive(Component, Default)]
pub(super) struct StatusRow(Vec<Icon>);

#[derive(Component)]
pub(super) struct HudConditions;

/// The size of one condition icon.
const ICON: f32 = 9.;
/// The cell of a condition in the Tibia `player-state-flags` strip, by its player-state bit
/// (Poison 1 -> 0 ... Feared 1048576 -> 20; the new mana shield, Agony and Powerless sit at
/// 26-28), and the hunger cell 31. The taints pick their cell by level. The other conditions
/// have no cell and show a glyph.
fn state_cell(key: &str) -> Option<u8> {
    Some(match key {
        "Poison" => 0,
        "Burning" => 1,
        "Energy" => 2,
        "Drunk" => 3,
        "Paralysed" => 5,
        "Haste" => 6,
        "In Fight" => 7,
        "Drowning" => 8,
        "Freezing" => 9,
        "Dazzled" => 10,
        "Cursed" => 11,
        "Bleeding" => 15,
        "Intense Hex" => 17,
        "Rooted" => 19,
        "Feared" => 20,
        "Mana Shield" => 26,
        "Agony" => 27,
        "Powerless" => 28,
        "Hungry" => 31,
        _ => return None,
    })
}
/// The tooltip of a state, `Icons` in modules/gamelib/player.lua of the reference client.
fn state_hint(icon: &Icon) -> String {
    match icon.key.as_str() {
        "Poison" => "You are poisoned",
        "Burning" => "You are burning",
        "Energy" => "You are electrified",
        "Bleeding" => "You are bleeding",
        "Agony" => "You are in agony",
        "Powerless" => "You are powerless",
        "Rooted" => "You are rooted",
        "Feared" => "You are feared",
        "Drunk" => "You are drunk",
        "Mana Shield" => "You are protected by a magic shield",
        "Paralysed" => "You are paralysed",
        "Haste" => "You are hasted",
        "In Fight" => "You may not logout during a fight",
        "Drowning" => "You are drowning",
        "Freezing" => "You are freezing",
        "Dazzled" => "You are dazzled",
        "Cursed" => "You are cursed",
        "Attributes" | "Skill bonus" => "You are strengthened",
        "Resting Area" => "You are within a resting area",
        "Hungry" => "You are hungry",
        _ => {
            return TIMER_LABELS
                .iter()
                .find(|(key, ..)| *key == icon.key)
                .map_or(icon.label.as_str(), |(_, name, _)| *name)
                .to_owned();
        }
    }
    .to_owned()
}
/// The art slot key of a state: its `player-state-flags-<cell>` strip cell, else `condition-`
/// and the lowercase key with every other character turned into a dash.
fn slot_key(icon: &Icon) -> String {
    if let Some(cell) = icon.cell {
        return format!("player-state-flags-{cell}");
    }
    let slug: String = icon
        .key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("condition-{}", slug.trim_matches('-'))
}

/// The art slot of a condition by its number in the server's catalogue.
pub(in crate::bevy_shell::game_ui) fn condition_art(icon: u8) -> &'static str {
    static SLOTS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        (0..=27)
            .map(|icon| {
                let key = icon_key(icon);
                slot_key(&Icon::new(key, key, 1))
            })
            .collect()
    });
    // The first one stands for a condition the client does not know.
    SLOTS
        .get(usize::from(icon))
        .or_else(|| SLOTS.first())
        .map_or("", String::as_str)
}

pub(super) fn setup(commands: &mut Commands, vitals: Entity, world: Entity) {
    let row = commands
        .spawn((
            Name::new("Status icons"),
            crate::bevy_shell::hints::LensHudTarget::Conditions,
            StatusRow::default(),
            Node {
                width: percent(100.),
                min_height: px(13.),
                display: Display::None,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: px(2.),
                row_gap: px(2.),
                padding: UiRect::horizontal(px(2.)),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(vitals).add_child(row);
    let hud = commands
        .spawn((
            Name::new("HUD condition icons"),
            StatusRow::default(),
            HudConditions,
            Node {
                position_type: PositionType::Absolute,
                left: percent(50.),
                top: percent(50.),
                margin: UiRect::left(px(-50.)),
                flex_direction: FlexDirection::Column,
                display: Display::None,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(world).add_child(hud);
}

#[derive(Component)]
pub(super) enum LiveFeedback {
    Follow,
    Shield,
}

pub(super) fn setup_live_feedback(commands: &mut Commands, skins: &Skins, vitals: Entity) {
    for kind in [LiveFeedback::Follow, LiveFeedback::Shield] {
        let label = commands
            .spawn((
                kind,
                source::text("", source::font(skins.font.clone(), true)),
                Node {
                    display: Display::None,
                    ..default()
                },
            ))
            .try_insert(TextLayout::default())
            .id();
        commands.entity(vitals).add_child(label);
    }
}

pub(super) fn project_live_feedback(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut refreshed: Local<Option<(u64, Duration)>>,
    mut labels: Query<(&LiveFeedback, &mut Text, &mut Node)>,
) {
    let actor = owner.play.as_ref().map(|play| {
        let now = time.elapsed();
        let live = play.link.actor_live_state();
        let shown = live.follow_target().is_some() || live.shield_capacity().is_some();
        let pause = Duration::from_secs(if shown { 3 } else { 12 });
        if refreshed.is_none_or(|(generation, last)| {
            generation != owner.generation() || now.saturating_sub(last) >= pause
        }) && play.link.quiet_read()
            && play.link.refresh_actor_live_state()
        {
            *refreshed = Some((owner.generation(), now));
        }
        play.link.actor_live_state()
    });
    if actor.is_none() {
        *refreshed = None;
    }
    for (kind, mut text, mut node) in &mut labels {
        let caption = actor.as_ref().and_then(|state| match kind {
            LiveFeedback::Follow => view::follow_feedback(state),
            LiveFeedback::Shield => view::shield_feedback(state),
        });
        if text.0 != caption.unwrap_or_default() {
            text.0 = caption.unwrap_or_default().into();
        }
        let display = if caption.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

#[derive(Clone, Copy)]
enum Read {
    Conditions,
    Rest,
    Battle,
    Mechanics,
}

/// The server pushes none of these states, and each read takes the one line to the server for a
/// round trip. A new session reads all of them; later they take turns.
#[derive(Default)]
pub(super) struct Reads {
    last: Option<(u64, Duration)>,
    turn: usize,
    vitals: Option<(u32, u32)>,
    changed: bool,
}

impl Reads {
    const ALL: [Read; 4] = [Read::Conditions, Read::Rest, Read::Battle, Read::Mechanics];
    /// Between two reads; each state is so read every ten seconds.
    const TURN: Duration = Duration::from_millis(2_500);
    /// Lost health or spent mana may come with a new condition, and one that ran out has to go:
    /// the conditions are then read this soon.
    const CHANGED: Duration = Duration::from_secs(1);

    fn due(&mut self, generation: u64, now: Duration, link: &PlayLink, ran_out: bool) -> Vec<Read> {
        let vitals = link.actor_vitals().map(|own| (own.health, own.mana));
        if let (Some(old), Some(new)) = (self.vitals, vitals) {
            self.changed |= new.0 < old.0 || new.1 < old.1;
        }
        self.vitals = vitals;
        let Some((_, last)) = self.last.filter(|(session, _)| *session == generation) else {
            self.last = Some((generation, now));
            return Self::ALL.to_vec();
        };
        let waited = now.saturating_sub(last);
        let changed = (self.changed || ran_out) && waited >= Self::CHANGED;
        if !changed && waited < Self::TURN || !link.quiet_read() {
            return Vec::new();
        }
        self.last = Some((generation, now));
        self.changed = false;
        if changed {
            return vec![Read::Conditions];
        }
        self.turn += 1;
        Self::ALL
            .get(self.turn % Self::ALL.len())
            .copied()
            .into_iter()
            .collect()
    }
}

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    time: Res<Time<Real>>,
    mut reads: Local<Reads>,
    mut rows: Query<(Entity, &mut StatusRow, &mut Node, Has<HudConditions>)>,
) {
    let mut next = Vec::new();
    if let Some(play) = &owner.play {
        let conditions = play.link.condition_status_panel();
        let rest = play.link.rest_status_panel();
        let battle = play.link.battle_instinct_status_panel();
        let mechanics = play.link.mechanics_status_panel();
        let now = time.elapsed();
        if conditions.selected || rest.selected || battle.selected || mechanics.selected {
            // Each existing request method owns capability selection and its pending guard.
            let link = &play.link;
            let ran_out = conditions.last_query.is_some_and(|asked| {
                conditions.snapshot.iter().any(|status| {
                    status.conditions.iter().any(|condition| {
                        u64::try_from(condition.remaining_ms).is_ok_and(|left| {
                            left > 0 && asked.elapsed() >= Duration::from_millis(left)
                        })
                    })
                })
            });
            for read in reads.due(owner.generation(), now, link, ran_out) {
                match read {
                    Read::Conditions => link.condition_status_request(),
                    Read::Rest => link.rest_status_request(),
                    Read::Battle => link.battle_instinct_status_request(),
                    Read::Mechanics => link.mechanics_status_request(),
                }
            }
        }
        if conditions.selected
            && conditions.error.is_none()
            && let Some(status) = &conditions.snapshot
        {
            // Sub-IDs identify simultaneous instances of skill/regeneration conditions.
            for id in 1..=27 {
                let count = status
                    .conditions
                    .iter()
                    .filter(|condition| {
                        condition.icon == id
                            && (condition.remaining_ms == -1 || condition.remaining_ms > 0)
                    })
                    .count();
                if count > 0 {
                    let label = icon_key(id);
                    let mut icon = Icon::new(label, label, count);
                    icon.hidden_on_bar = conditions.hidden.contains(&id);
                    next.push(icon);
                }
            }
        }
        if play
            .link
            .battle_panel()
            .combat
            .is_some_and(|state| state.in_fight)
        {
            next.push(Icon::new("In Fight", "⚔", 1));
        }
        // Keep the strip in player-state bit order, followed by the remaining conditions
        // in wire catalogue order.
        next.sort_by_key(|icon| icon.cell.unwrap_or(u8::MAX));
        if let Some(capacity) =
            view::shield_capacity(play.link.actor_live_state().shield_capacity())
        {
            if let Some(icon) = next.iter_mut().find(|icon| icon.key == "Mana Shield") {
                icon.capacity = Some(capacity);
            } else {
                let mut icon = Icon::new("Mana Shield", "Mana Shield", 1);
                icon.capacity = Some(capacity);
                icon.hidden_on_bar = conditions.hidden.contains(&17);
                next.push(icon);
            }
        }
        if rest.selected
            && rest.error.is_none()
            && let Some(status) = rest.snapshot
        {
            if status.inside_resting_area {
                next.push(Icon::new("Resting Area", "Rest", 1));
            }
            if status.food_remaining_ms == 0 {
                next.push(Icon::new("Hungry", "Hungry", 1));
            }
        }
        if let Some(taints) = play.link.boss_taints() {
            if taints.soul_war > 0 {
                let mut icon = Icon::new("Soul War", &lfmt!("Soul War {}", taints.soul_war), 1);
                icon.capacity = Some(taints.soul_war.to_string());
                icon.cell = Some(20 + taints.soul_war.min(5));
                next.push(icon);
            }
            if taints.rotten_blood > 0 || taints.rotten_blood_final {
                let mut icon = Icon::new(
                    "Rotten Blood",
                    &lfmt!("Rotten Blood {}", taints.rotten_blood),
                    1,
                );
                // Cells 32-35 draw one to four taints, 36-40 the final taint with none to four.
                let level = taints.rotten_blood.min(4);
                icon.cell = Some(if taints.rotten_blood_final {
                    36 + level
                } else {
                    31 + level
                });
                icon.capacity = Some(if taints.rotten_blood_final {
                    tr!("Final").into()
                } else {
                    taints.rotten_blood.to_string()
                });
                next.push(icon);
            }
        }
        if battle.selected
            && battle.error.is_none()
            && let Some(status) = battle.snapshot
            && status.active
        {
            let label = if status.melee == 0 && status.shielding == 0 {
                "Instinct ready"
            } else {
                "Instinct"
            };
            next.push(Icon::new("Battle Instinct", label, 1));
        }
        if mechanics.selected
            && mechanics.error.is_none()
            && let Some(status) = &mechanics.snapshot
        {
            // These timers belong to the player; deaths, dust and party-member
            // observations are not active conditions on the local character.
            let mut timers: Vec<_> = status
                .timers
                .iter()
                .filter(|timer| timer.remaining_ms > 0)
                .collect();
            timers.sort_by_key(|timer| &timer.key);
            for timer in timers {
                let label = TIMER_LABELS
                    .iter()
                    .find(|(key, ..)| *key == timer.key)
                    .map_or(timer.key.as_str(), |(_, _, short)| *short);
                next.push(Icon::new(&timer.key, label, 1));
            }
        }
        let prefs = play.view.preferences();
        if !prefs.special_condition_order.is_empty() || !prefs.condition_order.is_empty() {
            let order = prefs.ordered_condition_keys();
            next.sort_by_key(|icon| {
                order
                    .iter()
                    .position(|key| key == &icon.key)
                    .unwrap_or(usize::MAX)
            });
        }
    } else {
        *reads = Reads::default();
    }
    for (entity, mut shown, mut node, hud) in &mut rows {
        let visible: Vec<_> = next
            .iter()
            .filter(|icon| {
                owner.play.as_ref().is_some_and(|play| {
                    let prefs = play.view.preferences();
                    if matches!(icon.key.as_str(), "Resting Area" | "Hungry")
                        && !prefs.resource_hud.rest
                    {
                        false
                    } else if hud {
                        prefs.player_hud_enabled
                            && prefs.conditions_hud_enabled
                            && prefs.resource_hud.conditions
                            && !prefs.condition_hud_hidden.contains(&icon.key)
                    } else {
                        !icon.hidden_on_bar
                            && prefs.conditions_bar_enabled
                            && !prefs.condition_status_hidden.contains(&icon.key)
                    }
                })
            })
            .cloned()
            .collect();
        if shown.0 == visible {
            continue;
        }
        render_icons(&mut commands, &skins, entity, &mut node, &visible, hud);
        shown.0 = visible;
    }
}
fn render_icons(
    commands: &mut Commands,
    skins: &Skins,
    entity: Entity,
    node: &mut Node,
    next: &[Icon],
    hud: bool,
) {
    commands.entity(entity).despawn_children();
    node.display = if next.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    for icon in next {
        let container = commands
            .spawn((
                Name::new(icon.key.clone()),
                Node {
                    align_items: AlignItems::Center,
                    column_gap: px(1.),
                    ..default()
                },
            ))
            .id();
        if hud {
            // These icons lie over the map, so its clicks go through them.
            commands.entity(container).try_insert(Pickable::IGNORE);
        } else {
            commands
                .entity(container)
                .try_insert((Hovered::default(), Hint(state_hint(icon))));
        }
        let fallback: String = icon.label.chars().take(2).collect();
        let slot = super::super::art::spawn(
            commands,
            &skins.font,
            slot_key(icon),
            &fallback,
            Vec2::splat(ICON),
        );
        commands.entity(container).add_child(slot);
        let badge_text = icon
            .capacity
            .clone()
            .or_else(|| (icon.count > 1).then(|| icon.count.to_string()));
        if let Some(badge_text) = badge_text {
            let badge = commands
                .spawn((
                    Name::new(if hud {
                        "HUD condition count"
                    } else {
                        "Status count"
                    }),
                    source::text(badge_text, source::font(skins.font.clone(), true)),
                    Node {
                        padding: UiRect::horizontal(px(2.)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb_u8(90, 65, 15)),
                ))
                .id();
            commands.entity(container).add_child(badge);
        }
        commands.entity(entity).add_child(container);
    }
}

/// The tooltips of `onHarmonyChange` and `onSereneChange` in
/// game_interface/widgets/statsbar.lua of the reference client.
pub(super) fn monk_hint(
    owner: NonSend<HostOwner>,
    mut rows: Query<&mut Hint, With<super::MonkRow>>,
) {
    let vitals = owner
        .play
        .as_ref()
        .and_then(|play| play.link.actor_vitals());
    let text = vitals.map_or_else(String::new, |vitals| {
        let serene = if vitals.serene {
            "You are serene.\n\nYou remain serene if no more than 5 monsters or characters are directly beside you,\nand if no party members are within your sight."
        } else {
            "You are not serene.\n\nYou lose serenity if more than 5 monsters or characters are directly beside you,\nor if any party members are visible."
        };
        format!(
            "{}/5 Harmony\n\nHarmony is generated by specific abilities of your characters.\nThe more Harmony you have, the more bonuses you may gain from certain effects.\n\n{serene}",
            vitals.harmony
        )
    });
    for mut hint in &mut rows {
        Hint::show(&mut hint, &text);
    }
}

#[cfg(test)]
#[path = "status_icons/tests.rs"]
mod tests;
