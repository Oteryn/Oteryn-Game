//! Compact blessing ownership over the retained 0199 self-only query.
use super::*;
use crate::bevy_shell::local_art::Art;
use bevy::{
    picking::hover::Hovered,
    ui::ScrollPosition,
    ui_widgets::{Activate, ScrollArea},
    window::PrimaryWindow,
};
use std::time::Duration;

type BlessingLabel = (&'static str, &'static str, &'static str);
static BLESSINGS: std::sync::LazyLock<[BlessingLabel; 8]> = std::sync::LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    struct Blessing<'a> {
        storage_key: &'a str,
        name: &'a str,
    }
    #[derive(serde::Deserialize)]
    struct Catalogue<'a> {
        #[serde(borrow)]
        blessings: [Blessing<'a>; 8],
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Labels<'a> {
        #[serde(borrow)]
        abbreviations: [&'a str; 8],
    }
    let catalogue: Catalogue<'_> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../rulesets/character/blessings/catalogue.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid blessing catalogue: {error}"));
    let labels: Labels<'_> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/presentations/bindings/blessing-labels.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid blessing labels: {error}"));
    std::array::from_fn(|index| {
        let blessing = &catalogue.blessings[index];
        let key = blessing
            .storage_key
            .strip_prefix("oteryn:blessing.")
            .unwrap_or_else(|| unreachable!("Invalid blessing storage key"));
        (key, labels.abbreviations[index], blessing.name)
    })
});

#[test]
fn blessing_labels_load_in_catalogue_order() {
    for &(key, short, name) in BLESSINGS.iter() {
        assert!(!key.is_empty() && !name.is_empty() && !short.is_empty());
    }
}

/// The way to the Store as the original draws it in the list of blessings.
const STORE: Art = Art::new("images/button-store-small-up.png", 66, 20);

#[derive(Component)]
struct Panel(Entity);
#[derive(Component)]
struct Tooltip;
#[derive(Component)]
struct Details;
#[derive(Component)]
struct ToggleDetails;
#[derive(Default, Resource)]
struct Hover(bool);
#[derive(Default)]
struct State {
    generation: Option<u64>,
    snapshot: Option<Vec<String>>,
    copies: Vec<Option<(u8, u8)>>,
    last_refresh: Option<Duration>,
    hover_since: Option<Duration>,
}

/// Mount the panel and its projection together from the HUD's single spawn call.
pub(super) fn spawn(app: &mut App) {
    app.init_resource::<Hover>()
        .init_resource::<UiScale>()
        .add_systems(
            Startup,
            setup
                .after(super::setup)
                .after(crate::bevy_shell::ui::setup),
        )
        .add_systems(Update, project_details.after(super::project))
        .add_systems(Update, (hover, project).chain().after(super::project));
}
fn setup(mut commands: Commands, regions: Res<super::super::GameRegions>, skins: Res<Skins>) {
    let icons = commands
        .spawn(Node {
            width: percent(100.),
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(6.),
            row_gap: px(2.),
            ..default()
        })
        .id();
    let root = commands
        .spawn((
            Name::new("Blessings status"),
            Panel(icons),
            Hovered::default(),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                padding: UiRect::all(px(4.)),
                flex_direction: FlexDirection::Column,
                display: Display::None,
                ..default()
            },
        ))
        .id();
    let title = commands
        .spawn(source::text(
            "Blessings",
            source::font(skins.font.clone(), false),
        ))
        .id();
    let toggle = commands
        .spawn((
            bevy::ui_widgets::Button,
            ToggleDetails,
            source::text(
                "Ankh — blessing details",
                source::font(skins.font.clone(), false),
            ),
        ))
        .try_insert(bevy::picking::Pickable::default())
        .observe(toggle_details)
        .id();
    let store = commands
        .spawn((
            Name::new("blessings.store"),
            bevy::ui_widgets::Button,
            Node {
                align_self: AlignSelf::FlexStart,
                ..default()
            },
            super::super::parts::Symbol {
                pictures: [STORE; 2],
                size: [66., 20.],
                hover: oteryn_client_ui::tr!("Store").into(),
            },
        ))
        .with_child(source::text(
            oteryn_client_ui::tr!("Store"),
            source::font(skins.font.clone(), false),
        ))
        .observe(open_store)
        .id();
    let details = commands
        .spawn((
            ScrollArea,
            ScrollPosition::default(),
            Pickable::default(),
            GlobalZIndex(110),
            BackgroundColor(Color::srgb_u8(25, 25, 25)),
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                width: px(420.),
                max_height: px(480.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    let text = commands
        .spawn((
            Details,
            source::text("", source::font(skins.font.clone(), false)),
            Node {
                display: Display::None,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(details).add_child(text);
    commands
        .entity(root)
        .add_children(&[title, toggle, store, icons, details]);
    commands.entity(regions.equipment).add_child(root);
    commands
        .spawn((
            Name::new("Blessings tooltip"),
            Tooltip,
            source::text("", source::font(skins.font.clone(), false)),
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                padding: UiRect::all(px(6.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(25, 25, 25)),
            GlobalZIndex(120),
        ))
        .try_insert(TextLayout::default());
}
fn open_store(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    widget: Res<super::EquipmentWidget>,
) {
    if !widget.blessings || owner.input_locked() || !guard.allows(event.entity) {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.store_open_blessings();
    }
}
fn toggle_details(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    details: Query<Entity, With<Details>>,
    mut commands: Commands,
) {
    if !owner.input_locked() && guard.allows(event.entity) {
        for entity in &details {
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.display = if node.display == Display::None {
                        Display::Flex
                    } else {
                        Display::None
                    };
                });
        }
    }
}
fn ownership_text(keys: &[String]) -> String {
    let mut text = String::from("Blessing ownership\n");
    for (key, _, name) in *BLESSINGS {
        let owned = keys
            .iter()
            .any(|value| value == &format!("oteryn:blessing.{key}"));
        text.push_str(&format!(
            "{name}: {}\n",
            if owned { "owned" } else { "missing" }
        ));
    }
    text
}
fn details_text(keys: &[String]) -> String {
    let mut text = ownership_text(keys);
    text.push_str("Death penalty details\nRegular blessings and promotion reduce experience loss. Skill and magic progress are preserved on death.\nFive or more regular blessings protect equipment and containers; red or black skulls override this protection.\nTwist of Fate protects regular blessings on qualifying PvP deaths, rather than adding regular death-loss protection.\nExact next-death losses are unavailable in the ownership-only reply.");
    text
}
fn project_details(
    owner: NonSend<HostOwner>,
    mut details: Query<(&mut Text, &mut Node), With<Details>>,
) {
    for (mut text, mut node) in &mut details {
        let Some(play) = &owner.play else {
            if !text.0.is_empty() {
                text.0.clear();
            }
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        let panel = play.link.blessings_panel();
        let next = match (panel.holdings(), panel.current_details()) {
            (Some(keys), Some(details)) => format!(
                "{}\n{}\n{}",
                ownership_text(keys),
                oteryn_client_ui::cyclopedia_character::protection_heading(&details.forecast, None),
                panel.text()
            ),
            (Some(keys), None) if panel.extended_holdings.is_some() => {
                format!("{}\n{}", ownership_text(keys), panel.text())
            }
            (Some(keys), None) => details_text(keys),
            (None, _) => panel.text(),
        };
        if text.0 != next {
            text.0 = next;
        }
    }
}
fn hover(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    panels: Query<(Entity, &Hovered), With<Panel>>,
    mut hover: ResMut<Hover>,
) {
    hover.0 = !owner.input_locked()
        && panels
            .iter()
            .any(|(entity, hovered)| hovered.get() && guard.allows(entity));
}
// The independent queries keep panel nodes and the floating tooltip disjoint.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    time: Res<Time<Real>>,
    hover: Res<Hover>,
    mut widget: Option<ResMut<super::EquipmentWidget>>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut panels: Query<(&Panel, &mut Node), Without<Tooltip>>,
    mut tooltips: Query<(&mut Node, &mut Text), (With<Tooltip>, Without<Panel>)>,
    mut state: Local<State>,
) {
    let Ok((panel, mut root)) = panels.single_mut() else {
        return;
    };
    let Ok((mut tooltip, mut text)) = tooltips.single_mut() else {
        return;
    };
    // The Blessings key opens the panel of the session; the button closes both.
    if let Some(widget) = widget.as_mut().filter(|widget| !widget.blessings)
        && owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.blessings_panel().open)
    {
        widget.blessings = true;
    }
    let Some((play, character)) = owner
        .play
        .as_ref()
        .filter(|_| widget.as_ref().is_some_and(|widget| widget.blessings))
        .and_then(|play| {
            let character = play.link.cyclopedia_character_panel();
            // The panel opens from the inventory's Blessings button.
            character.selected.then_some((play, character))
        })
    else {
        if root.display != Display::None {
            root.display = Display::None;
        }
        if state.generation.is_some() {
            commands.entity(panel.0).despawn_children();
        }
        if !text.0.is_empty() {
            text.0.clear();
        }
        *state = State::default();
        if tooltip.display != Display::None {
            tooltip.display = Display::None;
        }
        return;
    };
    if root.display != Display::Flex {
        root.display = Display::Flex;
    }
    let now = time.elapsed();
    let new_session = state.generation != Some(owner.generation());
    if new_session {
        *state = State {
            generation: Some(owner.generation()),
            ..default()
        };
    }
    // Ownership has no pushed wire delta. Reuse the existing query, bounded to one
    // refresh per five seconds through the shared Cyclopedia request queue.
    if state
        .last_refresh
        .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(5))
        && !character.blessings.pending
    {
        play.link.blessings_set_open(true);
        play.link.blessings_request();
        state.last_refresh = Some(now);
    }
    let blessings = character.blessings;
    let snapshot = blessings.holdings();
    let copies: Vec<_> = BLESSINGS
        .iter()
        .map(|(key, ..)| blessings.copies(&format!("oteryn:blessing.{key}")))
        .collect();
    if new_session || state.snapshot.as_deref() != snapshot || state.copies != copies {
        commands.entity(panel.0).despawn_children();
        if let Some(keys) = snapshot {
            for ((key, short, _), copies) in BLESSINGS.iter().zip(&copies) {
                let key = format!("oteryn:blessing.{key}");
                // Held, and in brackets bought in the Store.
                let short = copies.map_or_else(
                    || (*short).to_owned(),
                    |(held, store)| format!("{short} {held} ({store})"),
                );
                icon(
                    &mut commands,
                    &skins,
                    panel.0,
                    &key,
                    &short,
                    keys.contains(&key),
                );
            }
            // Do not drop a blessing introduced by a newer server/model.
            for key in keys {
                if !BLESSINGS
                    .iter()
                    .any(|(known, _, _)| key.strip_prefix("oteryn:blessing.") == Some(*known))
                {
                    icon(&mut commands, &skins, panel.0, key, &label(key), true);
                }
            }
        }
        state.snapshot = snapshot.map(<[String]>::to_vec);
        state.copies = copies;
    }
    let next = snapshot.map_or_else(
        || {
            blessings
                .feedback
                .unwrap_or("Waiting for blessing state from the server.")
                .to_owned()
        },
        |keys| {
            if keys.is_empty() {
                "You are not protected by any blessing.".into()
            } else {
                format!(
                    "Active blessings:\n{}",
                    keys.iter()
                        .map(|key| label(key))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            }
        },
    );
    if text.0 != next {
        text.0 = next;
    }
    if !hover.0 || !owner.settings.preferences.tooltips_enabled {
        state.hover_since = None;
        if tooltip.display != Display::None {
            tooltip.display = Display::None;
        }
        return;
    }
    let since = *state.hover_since.get_or_insert(now);
    if now.saturating_sub(since)
        < Duration::from_millis(u64::from(owner.settings.preferences.tooltip_delay_ms))
    {
        if tooltip.display != Display::None {
            tooltip.display = Display::None;
        }
        return;
    }
    if let Ok(window) = windows.single()
        && window.focused
        && let Some(pointer) = window.cursor_position()
    {
        let size = Vec2::new(window.width(), window.height()) / scale.0;
        let width = (size.x - 8.).clamp(1., 280.);
        let height = (text.0.lines().count() as f32 * 13. + 12.).min(size.y);
        let position = (pointer / scale.0 + Vec2::new(12., 20.))
            .min((size - Vec2::new(width, height)).max(Vec2::ZERO));
        if tooltip.left != px(position.x)
            || tooltip.top != px(position.y)
            || tooltip.width != px(width)
            || tooltip.max_height != px(size.y)
            || tooltip.display != Display::Flex
            || tooltip.overflow != Overflow::clip()
        {
            tooltip.left = px(position.x);
            tooltip.top = px(position.y);
            tooltip.width = px(width);
            tooltip.max_height = px(size.y);
            tooltip.overflow = Overflow::clip();
            tooltip.display = Display::Flex;
        }
    } else if tooltip.display != Display::None {
        tooltip.display = Display::None;
    }
}
fn icon(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: &str,
    short: &str,
    active: bool,
) {
    let entity = commands
        .spawn((
            Name::new(key.to_owned()),
            source::text(
                format!("{} {short}", if active { "+" } else { "-" }),
                source::font(skins.font.clone(), false),
            ),
        ))
        .try_insert(TextColor(if active {
            Color::srgb_u8(120, 220, 120)
        } else {
            source::DISABLED_TEXT_COLOR
        }))
        .id();
    commands.entity(parent).add_child(entity);
}
fn label(key: &str) -> String {
    let short = key.strip_prefix("oteryn:blessing.").unwrap_or(key);
    BLESSINGS
        .iter()
        .find(|(known, _, _)| *known == short)
        .map_or_else(
            || short.replace('_', " "),
            |(_, _, name)| (*name).to_owned(),
        )
}
#[cfg(test)]
#[path = "blessings/tests.rs"]
mod tests;
