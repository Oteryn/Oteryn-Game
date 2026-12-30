//! "Set" of a category as `quickloot.lua` runs it: the window gives way to the target cursor and
//! the next left click names the container. Any other button and Escape give up.
use super::*;
use crate::bevy_shell::game_ui::inventory::ItemUnder;
use bevy::picking::{events::PointerClick, hover::HoverMap, pointer::PointerButton};
use oteryn_session::ItemHandle;

const INVALID: &str = "You can only select containers you carry in your inventory.";

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub key: Key,
    pub kind: DestinationKind,
    pub category: Option<Category>,
    /// Below the row of the category, for an answer to the player.
    pub notes: Entity,
}
struct Picking {
    target: Target,
    overlay: Entity,
}
#[derive(Resource, Default)]
pub(in crate::bevy_shell) struct LootPick(Option<Picking>);
impl LootPick {
    pub(in crate::bevy_shell) fn active(&self) -> bool {
        self.0.is_some()
    }
}

/// Why the category may not get a container of its own now.
fn refused(play: &crate::bevy_shell::owner::ActivePlay, target: Target) -> Option<&'static str> {
    if target.kind == DestinationKind::Loot && target.category.is_none() {
        return None;
    }
    let (selected, premium) = play.link.quick_loot_premium();
    (selected && premium != Some(true)).then(|| {
        oteryn_client_ui::localization::tr("Premium access has expired or could not be confirmed.")
    })
}

fn note(commands: &mut Commands, skins: &Skins, target: Target, value: &str) {
    commands.entity(target.notes).despawn_children();
    text(commands, skins, target.notes, value);
}

pub(super) fn begin(
    commands: &mut Commands,
    skins: &Skins,
    play: &crate::bevy_shell::owner::ActivePlay,
    window: Option<Entity>,
    pick: &mut LootPick,
    target: Target,
) {
    let Some(window) = window.filter(|_| !pick.active()) else {
        return;
    };
    if let Some(reason) = refused(play, target) {
        note(commands, skins, target, reason);
        return;
    }
    commands.entity(target.notes).despawn_children();
    commands.entity(window).try_insert(Visibility::Hidden);
    let overlay = commands
        .spawn((
            Name::new("quick_loot.crosshair"),
            GameModal,
            GlobalZIndex(199),
            // The slots below keep their hover; the modal fence keeps their clicks from them.
            Pickable {
                should_block_lower: false,
                is_hoverable: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
        ))
        .observe(choose)
        .id();
    pick.0 = Some(Picking { target, overlay });
}

fn end(commands: &mut Commands, state: &State, pick: &mut LootPick) -> Option<Target> {
    let Picking { target, overlay } = pick.0.take()?;
    commands.entity(overlay).despawn();
    if let Some(widgets) = &state.widgets {
        commands
            .entity(widgets.overlay)
            .try_insert(Visibility::Inherited);
    }
    Some(target)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the click reads the slots, the session and the window at once"
)]
fn choose(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    items: ItemUnder,
    hover: Option<Res<HoverMap>>,
    skins: Res<Skins>,
    mut pick: ResMut<LootPick>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Some(target) = end(&mut commands, &state, &mut pick) else {
        return;
    };
    let (PointerButton::Primary, Some((key, panel)), Some(play)) =
        (event.button, &state.snapshot, &owner.play)
    else {
        return;
    };
    if *key != target.key
        || key.generation != owner.generation()
        || owner.input_locked()
        || play.view.gameplay_input_blocked(&play.link)
        || play.link.quick_loot_panel() != *panel
        || panel.pending.is_some()
    {
        return;
    }
    if let Some(reason) = refused(play, target) {
        note(&mut commands, &skins, target, reason);
        return;
    }
    let container: Option<ItemHandle> = hover
        .as_deref()
        .and_then(|hover| hover.get(&event.pointer.id))
        .and_then(|under| {
            under
                .keys()
                .find_map(|entity| items.handle(*entity, &owner))
        })
        .filter(|handle| destinations::carried_containers(play).contains_key(handle));
    let Some(container) = container else {
        note(&mut commands, &skins, target, INVALID);
        return;
    };
    play.link.quick_loot_dispatch_bound(
        panel,
        Kind::Request(Action::Managed(DestinationEdit::Set(
            target.kind,
            target.category,
            Some(container),
        ))),
    );
}

/// Ends the choice on Escape and with the window it belongs to.
pub(in crate::bevy_shell::game_ui::quick_loot) fn watch(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut pick: ResMut<LootPick>,
    mut commands: Commands,
) {
    let escape = events.read().any(|event| {
        event.key_code == KeyCode::Escape && event.state == bevy::input::ButtonState::Pressed
    });
    let Some(picking) = &pick.0 else {
        return;
    };
    let current = state
        .snapshot
        .as_ref()
        .is_some_and(|(key, _)| *key == picking.target.key);
    if !current || owner.input_locked() || escape && guard.allows(picking.overlay) {
        end(&mut commands, &state, &mut pick);
    }
}
