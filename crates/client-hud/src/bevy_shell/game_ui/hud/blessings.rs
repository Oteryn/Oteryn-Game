//! The blessings window over the retained 0199 self-only query.
use super::*;
use crate::bevy_shell::{
    game_ui::{
        GameModal,
        dialog::dialog_frame,
        parts::{Symbol, Tile, tile},
        shared,
    },
    local_art::{Art, skin::Dress},
    ui::window_layout::WindowLayer,
    window_drag::DraggableDialog,
};
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    picking::hover::Hovered,
    ui::ScrollPosition,
    ui_widgets::{Activate, ScrollArea},
    window::PrimaryWindow,
};
use std::time::Duration;

pub type BlessingLabel = (&'static str, &'static str, &'static str);
pub static BLESSINGS: std::sync::LazyLock<[BlessingLabel; 8]> = std::sync::LazyLock::new(|| {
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
pub const STORE: Art = Art::new("images/button-store-small-up.png", 66, 20);
/// The width of Tibia's own window.
const WIDTH: f32 = 615.;
/// The picture of a blessing, its frame of one pixel around it.
const SLOT: f32 = 64.;
/// The blessings from left to right, as the original has them.
const PLACES: [&str; 8] = [
    "twist_of_fate",
    "the_wisdom_of_solitude",
    "the_spark_of_the_phoenix",
    "the_fire_of_the_suns",
    "the_spiritual_shielding",
    "the_embrace_of_tibia",
    "heart_of_the_mountain",
    "blood_of_the_mountain",
];
/// What stands below the picture: the owned copies or the way to the Store.
const AMOUNT: Vec2 = Vec2::new(66., 20.);
/// The highest list of details; the longer text scrolls.
const DETAILS: f32 = 300.;

/// The window's layer and the row of the eight blessings.
#[derive(Component)]
struct Panel(Entity);
/// The part that tells the active blessings while the pointer is over it.
#[derive(Component)]
pub struct Owned;
/// The server's word in the place of the blessings that are not known yet.
#[derive(Component)]
struct Waiting;
/// A picture with a word of its own for the pointer.
#[derive(Component)]
pub struct Slot;
/// The short rules of a death, in the place of the closed details.
#[derive(Component)]
pub struct Rules;
/// The frame about the promotion; it shows once the server has told it.
#[derive(Component)]
pub struct Promotion;
#[derive(Component)]
pub struct PromotionText;
#[derive(Component)]
struct Tooltip;
#[derive(Component)]
pub struct Details;
#[derive(Component)]
pub struct ToggleDetails;
#[derive(Default, Resource)]
pub struct Hover(pub bool);
#[derive(Default)]
struct State {
    generation: Option<u64>,
    snapshot: Option<Vec<String>>,
    copies: Vec<Option<(u8, u8)>>,
    last_refresh: Option<Duration>,
    hover_since: Option<Duration>,
}

/// Mount the panel and its projection together from the HUD's single spawn call.
pub fn spawn(app: &mut App) {
    app.init_resource::<Hover>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .init_resource::<UiScale>()
        .add_systems(
            Startup,
            setup
                .after(super::setup)
                .after(crate::bevy_shell::ui::setup),
        )
        .add_systems(
            Update,
            (project_details, project_promotion, waiting).after(super::project),
        )
        .add_systems(
            Update,
            (keyboard, hover, project).chain().after(super::project),
        );
}
fn setup(mut commands: Commands, skins: Res<Skins>) {
    let root = commands
        .spawn((
            GameModal,
            WindowLayer("blessings"),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
        ))
        .id();
    let window = commands
        .spawn((
            Name::new("Blessings window"),
            DraggableDialog,
            dialog_frame(skins.frame.clone()),
            Node {
                width: px(WIDTH),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect::new(px(16.), px(16.), px(29.), px(16.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(
        &mut commands,
        window,
        oteryn_client_ui::tr!("Blessings"),
        skins.font.clone(),
    );
    let owned = section(
        &mut commands,
        &skins,
        window,
        oteryn_client_ui::tr!("Blessings"),
    );
    commands
        .entity(owned)
        .try_insert((Name::new("Blessings status"), Owned, Hovered::default()));
    let icons = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                column_gap: px(5.),
                row_gap: px(5.),
                ..default()
            },
            ChildOf(owned),
        ))
        .id();
    commands.entity(root).try_insert(Panel(icons));
    wrapped(&mut commands, &skins, owned, "", Waiting);
    let promotion = section(
        &mut commands,
        &skins,
        window,
        oteryn_client_ui::tr!("Promotion"),
    );
    commands
        .entity(promotion)
        .try_insert((Name::new("blessings.promotion"), Promotion))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = Display::None;
            node.min_height = px(74.);
            node.flex_shrink = 0.;
            node.justify_content = JustifyContent::Center;
        });
    wrapped(&mut commands, &skins, promotion, "", PromotionText);
    let death = section(
        &mut commands,
        &skins,
        window,
        oteryn_client_ui::tr!("Blessings / death protection"),
    );
    rules(&mut commands, &skins, death);
    let details = commands
        .spawn((
            ScrollArea,
            ScrollPosition::default(),
            Pickable::default(),
            Node {
                flex_direction: FlexDirection::Column,
                width: percent(100.),
                min_height: px(0.),
                max_height: px(DETAILS),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ChildOf(death),
        ))
        .id();
    let text = wrapped(&mut commands, &skins, details, "", Details);
    commands
        .entity(text)
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    commands.spawn((
        Name::new("blessings.separator"),
        Dress::Groove,
        Node {
            width: percent(100.),
            height: px(2.),
            flex_shrink: 0.,
            border: UiRect::bottom(px(1.)),
            ..default()
        },
        BorderColor::all(Color::srgb_u8(112, 112, 112)),
        BackgroundColor(Color::srgb_u8(31, 31, 31)),
        ChildOf(window),
    ));
    footer(&mut commands, &skins, window);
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
            GlobalZIndex(140),
        ))
        .try_insert(TextLayout::default());
}

/// A framed part of the window under its own title.
fn section(commands: &mut Commands, skins: &Skins, window: Entity, title: &str) -> Entity {
    let part = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                min_height: px(0.),
                padding: UiRect::new(px(10.), px(10.), px(27.), px(10.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(2.),
                ..default()
            },
            ChildOf(window),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: percent(100.),
                height: px(17.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(part),
        ))
        .id();
    commands.spawn((
        source::text(title, source::font(skins.font.clone(), false)),
        ChildOf(head),
    ));
    part
}

/// A text that breaks at the width of its part.
fn wrapped(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: &str,
    role: impl Component,
) -> Entity {
    commands
        .spawn((
            role,
            source::text(value, source::font(skins.font.clone(), false)),
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .try_insert(TextLayout::default())
        .id()
}

fn rules(commands: &mut Commands, skins: &Skins, parent: Entity) {
    let list = commands
        .spawn((
            Rules,
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                // From one rule to the next 17 pixels.
                row_gap: px(4.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for rule in DEATH {
        let row = commands
            .spawn((
                Node {
                    width: percent(100.),
                    column_gap: px(5.),
                    ..default()
                },
                ChildOf(list),
            ))
            .id();
        commands.spawn((
            source::text("\u{2022}", source::font(skins.font.clone(), false)),
            Node {
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(row),
        ));
        commands
            .spawn((
                source::text(rule, source::font(skins.font.clone(), false)),
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    ..default()
                },
                ChildOf(row),
            ))
            .try_insert(TextLayout::default());
    }
}

/// The Store at the left, the details and Close at the right.
fn footer(commands: &mut Commands, skins: &Skins, window: Entity) {
    let row = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(5.),
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(window),
        ))
        .id();
    let store = store_button(commands, skins, row);
    commands
        .entity(store)
        .try_insert(Name::new("blessings.store"));
    commands.spawn((
        Node {
            flex_grow: 1.,
            ..default()
        },
        ChildOf(row),
    ));
    let holder = commands
        .spawn((
            source::frame(skins.buttons.up.clone(), [1.; 4]),
            Node {
                height: px(20.),
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(row),
        ))
        .id();
    commands
        .spawn((
            bevy::ui_widgets::Button,
            TabIndex(0),
            ToggleDetails,
            source::text(
                "Ankh — blessing details",
                source::font(skins.font.clone(), false),
            ),
            Node {
                padding: UiRect::axes(px(6.), px(3.)),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(holder),
        ))
        .try_insert(Pickable::default())
        .observe(toggle_details);
    commands
        .spawn((
            Name::new("blessings.close"),
            source::button(skins.buttons.clone(), 43.),
            ChildOf(row),
        ))
        .with_child(source::button_caption(
            oteryn_client_ui::tr!("Close"),
            skins.font.clone(),
        ))
        .observe(press_close);
}

fn store_button(commands: &mut Commands, skins: &Skins, parent: Entity) -> Entity {
    commands
        .spawn((
            source::button(skins.buttons.clone(), AMOUNT.x),
            Symbol {
                pictures: [STORE; 2],
                size: [AMOUNT.x, AMOUNT.y],
                hover: oteryn_client_ui::tr!("Store").into(),
            },
            ChildOf(parent),
        ))
        .with_child(source::button_caption(
            oteryn_client_ui::tr!("Store"),
            skins.font.clone(),
        ))
        .observe(open_store)
        .id()
}

/// The session's panel opens the window again, so both are closed together.
pub fn close(owner: &HostOwner, widget: &mut super::EquipmentWidget) {
    widget.blessings = false;
    if let Some(play) = &owner.play {
        play.link.blessings_set_open(false);
    }
}
fn press_close(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut widget: ResMut<super::EquipmentWidget>,
) {
    if guard.allows(event.entity) {
        close(&owner, &mut widget);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    layers: Query<Entity, With<Panel>>,
    widget: Option<ResMut<super::EquipmentWidget>>,
) {
    let pressed = events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if pressed
        && let Some(mut widget) = widget.filter(|widget| widget.blessings)
        && layers.iter().any(|layer| guard.allows(layer))
    {
        close(&owner, &mut widget);
    }
}
fn waiting(owner: NonSend<HostOwner>, mut words: Query<(&mut Text, &mut Node), With<Waiting>>) {
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.blessings_panel();
    let next = panel
        .holdings()
        .is_none()
        .then(|| panel.feedback.unwrap_or(WAITING));
    for (mut text, mut node) in &mut words {
        let display = if next.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        if let Some(next) = next
            && text.0 != next
        {
            text.0 = next.to_owned();
        }
    }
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
/// The server's details and the short rules; one of the two shows.
type DeathText = Or<(With<Details>, With<Rules>)>;

fn toggle_details(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    parts: Query<Entity, DeathText>,
    mut commands: Commands,
) {
    if !owner.input_locked() && guard.allows(event.entity) {
        // One of the two shows: the short rules or the server's details. The guard reads the
        // nodes, so they change through commands.
        for part in &parts {
            commands
                .entity(part)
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
const WAITING: &str = "Waiting for blessing state from the server.";
const DEATH: [&str; 4] = [
    "Regular blessings and promotion reduce experience loss. Skill and magic progress are preserved on death.",
    "Five or more regular blessings protect equipment and containers; red or black skulls override this protection.",
    "Twist of Fate protects regular blessings on qualifying PvP deaths, rather than adding regular death-loss protection.",
    "Exact next-death losses are unavailable in the ownership-only reply.",
];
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
    text.push_str("Death penalty details");
    for rule in DEATH {
        text.push('\n');
        text.push_str(rule);
    }
    text
}
fn project_details(
    owner: NonSend<HostOwner>,
    mut details: Query<&mut Text, With<Details>>,
    mut parts: Query<(&mut Node, Has<Details>), DeathText>,
) {
    if owner.play.is_none() {
        for (mut node, details) in &mut parts {
            let display = if details {
                Display::None
            } else {
                Display::Flex
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    for mut text in &mut details {
        let Some(play) = &owner.play else {
            if !text.0.is_empty() {
                text.0.clear();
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
fn project_promotion(
    owner: NonSend<HostOwner>,
    mut frames: Query<&mut Node, With<Promotion>>,
    mut texts: Query<&mut Text, With<PromotionText>>,
) {
    let known = owner.play.as_ref().and_then(|play| {
        let panel = play.link.blessings_panel();
        panel.current_details().map(|details| {
            oteryn_client_ui::cyclopedia_character::promotion_text(&details.forecast, None)
        })
    });
    let display = if known.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut frames {
        if node.display != display {
            node.display = display;
        }
    }
    for mut text in &mut texts {
        if let Some(known) = &known
            && text.0 != *known
        {
            text.0.clone_from(known);
        }
    }
}
pub fn hover(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    panels: Query<(Entity, &Hovered), With<Owned>>,
    slots: Query<&Hovered, With<Slot>>,
    mut hover: ResMut<Hover>,
) {
    hover.0 = !owner.input_locked()
        && !slots.iter().any(Hovered::get)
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
    // The window belongs to the character that it was opened for.
    if state
        .generation
        .is_some_and(|shown| owner.play.is_none() || shown != owner.generation())
        && let Some(widget) = widget.as_mut()
    {
        widget.blessings = false;
    }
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
    // refresh per half a minute through the shared Cyclopedia request queue.
    if state
        .last_refresh
        .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(30))
        && !character.blessings.pending
        && play.link.quiet_read()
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
            let places = PLACES.iter().filter_map(|place| {
                BLESSINGS
                    .iter()
                    .zip(&copies)
                    .find(|((key, ..), _)| key == place)
            });
            for ((key, short, _), copies) in places {
                let key = format!("oteryn:blessing.{key}");
                let active = keys.contains(&key);
                // Held, and in brackets bought in the Store; the field of a held one has
                // the numbers alone.
                let text = match copies {
                    Some((held, store)) if active => format!("{held} ({store})"),
                    Some((held, store)) => format!("- {short} {held} ({store})"),
                    None => format!("{} {short}", if active { "+" } else { "-" }),
                };
                icon(&mut commands, &skins, panel.0, &key, &text, active);
            }
            // Do not drop a blessing introduced by a newer server/model.
            for key in keys {
                if !BLESSINGS
                    .iter()
                    .any(|(known, _, _)| key.strip_prefix("oteryn:blessing.") == Some(*known))
                {
                    let text = format!("+ {}", label(key));
                    icon(&mut commands, &skins, panel.0, key, &text, true);
                }
            }
        }
        state.snapshot = snapshot.map(<[String]>::to_vec);
        state.copies = copies;
    }
    let next = snapshot.map_or_else(
        || blessings.feedback.unwrap_or(WAITING).to_owned(),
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
/// A blessing: its picture and below it the owned copies, or the way to the Store.
pub fn icon(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: &str,
    text: &str,
    active: bool,
) {
    let cell = commands
        .spawn((
            Node {
                width: px(AMOUNT.x),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(2.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let product = key.replacen("oteryn:blessing.", "store:blessing:", 1);
    let slot = tile(
        commands,
        skins,
        cell,
        Tile {
            picture: shared::store_product(&product),
            size: SLOT,
            disabled: !active,
            hover: label(key),
            ..default()
        },
    );
    commands.entity(slot).try_insert(Slot);
    let room = if active {
        commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                Node {
                    width: px(AMOUNT.x),
                    min_height: px(AMOUNT.y),
                    padding: UiRect::horizontal(px(4.)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                ChildOf(cell),
            ))
            .id()
    } else {
        store_button(commands, skins, cell);
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(4.),
                    right: px(1.),
                    bottom: px(2.),
                    ..default()
                },
                ZIndex(3),
                Pickable::IGNORE,
                ChildOf(slot),
            ))
            .id()
    };
    commands
        .spawn((
            Name::new(key.to_owned()),
            source::text(text, source::font(skins.font.clone(), false)),
            Node {
                max_width: percent(100.),
                ..default()
            },
            ChildOf(room),
        ))
        .try_insert((
            TextLayout::default(),
            TextColor(if active {
                Color::srgb_u8(120, 220, 120)
            } else {
                source::DISABLED_TEXT_COLOR
            }),
        ));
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
