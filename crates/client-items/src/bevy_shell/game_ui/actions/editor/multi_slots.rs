//! The places I-III of the multi-action window take the buttons of the bar and change places, as
//! in OTClient's `ActionButtonLogic.lua`.
use super::*;
use crate::bevy_shell::game_ui::actions::{
    ActionControl, Generation, ROW_SLOTS, drag_picture::SlotDrag,
};
use crate::bevy_shell::ui::sheet;
use bevy::picking::{
    events::{PointerCancel, PointerDragDrop, PointerDragEnd, PointerDragStart},
    hover::Hovered,
    pointer::PointerButton,
};

const PLACE: f32 = 34.;
const NUMERALS: [&str; 3] = ["I", "II", "III"];
pub(super) const SCRIM: Color = Color::srgba(0., 0., 0., 0.65);

/// One of the three places.
#[derive(Component)]
pub struct Place(pub usize);
/// The words of the action in a place.
#[derive(Component)]
pub struct PlaceText(pub usize);

/// The actions a button brings into a multi-action: none for a kind that cannot be a part of one.
pub(super) fn parts(saved: Option<&BarAction>) -> Vec<BarAction> {
    match saved {
        Some(BarAction::Multi { actions }) => actions.clone(),
        Some(
            action @ (BarAction::Spell { .. }
            | BarAction::ParameterSpell { .. }
            | BarAction::Text { .. }
            | BarAction::Use { .. }
            | BarAction::Equip { .. }),
        ) => vec![action.clone()],
        _ => Vec::new(),
    }
}

fn saved(owner: &HostOwner, slot: usize) -> Option<BarAction> {
    let link = &owner.play.as_ref()?.link;
    link.slot_snapshot(slot)
        .and_then(|snapshot| snapshot.action)
        .or_else(|| catalog::bound_spell(owner, slot))
}

/// Two places change their actions; an empty one takes the action behind the others.
fn swap<T>(places: &mut Vec<T>, from: usize, to: usize) {
    if from >= places.len() {
        return;
    }
    if to < places.len() {
        places.swap(from, to);
    } else {
        let place = places.remove(from);
        places.push(place);
    }
}

/// The buttons whose actions are now in the saved multi-action become empty: all actions of the
/// button must still be in the places it filled. They keep their actions until then, so closing
/// the window loses nothing.
pub(super) fn clear_sources(owner: &HostOwner, sources: &[Option<usize>], moved: &[BarAction]) {
    let Some(play) = &owner.play else {
        return;
    };
    for &slot in sources.iter().flatten() {
        let actions = parts(saved(owner, slot).as_ref());
        let mut kept: Vec<&BarAction> = (sources.iter().zip(moved))
            .filter_map(|(source, action)| (*source == Some(slot)).then_some(action))
            .collect();
        let all = actions.iter().all(|action| {
            let place = kept.iter().position(|kept| *kept == action);
            place.map(|place| kept.remove(place)).is_some()
        });
        if !actions.is_empty() && all {
            play.link.clear_bar_action(slot);
            play.link.assign_spell_slot(slot, None);
        }
    }
}

pub(super) fn spawn(commands: &mut Commands, parent: Entity, skins: &Skins) {
    let row = commands
        .spawn((
            sheet::styled(
                "action_editor.places",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    for (index, numeral) in NUMERALS.into_iter().enumerate() {
        let place = commands
            .spawn((
                Place(index),
                Hovered::default(),
                source::frame(skins.inset.clone(), [1.; 4]),
                sheet::styled(
                    "action_editor.place",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        height: px(PLACE),
                        align_items: AlignItems::Center,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
                ChildOf(row),
            ))
            .observe(hold)
            .observe(drop_on_place)
            .observe(let_go)
            .observe(cancel)
            .id();
        commands.spawn((
            source::text(numeral, source::font(skins.font.clone(), true)),
            ChildOf(place),
        ));
        commands.spawn((
            PlaceText(index),
            source::text("", source::font(skins.font.clone(), false)),
            ChildOf(place),
        ));
    }
}

fn hold(
    event: On<PointerDragStart>,
    guard: ModalGuard,
    places: Query<&Place>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) || owner.modal_active()
    {
        return;
    }
    if let Ok(place) = places.get(event.entity)
        && let Some(draft) = &state.multi
        && place.0 < draft.len()
    {
        state.held = Some(place.0);
    }
}

fn let_go(_: On<PointerDragEnd>, mut state: ResMut<EditorState>) {
    state.held = None;
}

fn cancel(_: On<PointerCancel>, mut state: ResMut<EditorState>) {
    state.held = None;
}

fn drop_on_place(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    places: Query<&Place>,
    slots: Query<(&ActionControl, &Generation)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
) {
    if event.button != PointerButton::Primary
        || !guard.allows(event.entity)
        || owner.modal_active()
        || !state.composing()
    {
        return;
    }
    let Ok(&Place(to)) = places.get(event.entity) else {
        return;
    };
    let Some((edited, generation)) = state.selected.filter(|(_, at)| *at == owner.generation())
    else {
        return;
    };
    let mut draft = state.multi.clone().unwrap_or_default();
    let mut taken = state.taken.clone();
    taken.resize(draft.len(), None);
    if let Ok(&Place(from)) = places.get(event.dropped) {
        if state.held != Some(from) || from == to {
            return;
        }
        swap(&mut draft, from, to);
        swap(&mut taken, from, to);
    } else if let Ok((&ActionControl::Slot(from), source)) = slots.get(event.dropped) {
        if source.0 != generation || from == edited || locked(&owner, from) {
            return;
        }
        let bar = saved(&owner, from);
        let actions = parts(bar.as_ref());
        let Some(first) = actions.first() else {
            return;
        };
        let here = (taken.iter().zip(&draft))
            .position(|(source, action)| *source == Some(from) && action == first);
        if matches!(bar, Some(BarAction::Multi { .. })) {
            taken = vec![Some(from); actions.len()];
            draft = actions;
        } else if let Some(here) = here {
            // The same button dropped again moves its action.
            swap(&mut draft, here, to);
            swap(&mut taken, here, to);
        } else if let (Some(place), Some(source)) = (draft.get_mut(to), taken.get_mut(to)) {
            place.clone_from(first);
            *source = Some(from);
        } else {
            draft.push(first.clone());
            taken.push(Some(from));
        }
    } else {
        return;
    }
    state.pending = None;
    state.message = assign::multi_message(&draft);
    state.multi = Some(draft);
    state.taken = taken;
}

fn locked(owner: &HostOwner, slot: usize) -> bool {
    owner.play.as_ref().is_none_or(|play| {
        let layout = play.link.bar_layout();
        layout
            .rows
            .get(slot / ROW_SLOTS)
            .is_none_or(|row| row.locked)
    })
}

/// While a multi-action is composed the pointer reaches the bars beside the window; the window
/// still locks every other input. The next window opens in the middle again.
pub(super) fn open_bars(
    mut commands: Commands,
    state: Res<EditorState>,
    mut roots: Query<(Entity, &mut BackgroundColor, Has<Pickable>), With<EditorRoot>>,
    mut panels: Query<&mut UiTransform, With<kinds::Panel>>,
) {
    let composing = state.composing();
    for (entity, mut color, open) in &mut roots {
        if composing && !open {
            commands.entity(entity).try_insert(Pickable::IGNORE);
            color.0 = Color::NONE;
        } else if !composing && open {
            commands.entity(entity).try_remove::<Pickable>();
            color.0 = SCRIM;
        }
    }
    if !state.active() {
        for mut transform in &mut panels {
            if transform.translation != Val2::ZERO {
                transform.translation = Val2::ZERO;
            }
        }
    }
}

/// The words of the three places and the white border of the one below a dragged action.
pub(super) fn project(
    mut commands: Commands,
    state: Res<EditorState>,
    drag: Res<SlotDrag>,
    mut texts: Query<(&PlaceText, &mut Text)>,
    places: Query<(Entity, &Place, &Hovered, Has<Outline>)>,
) {
    let draft = state.multi.as_deref().unwrap_or_default();
    for (place, mut text) in &mut texts {
        let words = draft
            .get(place.0)
            .map_or_else(|| tr!("Empty").to_owned(), assign::action_label);
        if text.0 != words {
            text.0 = words;
        }
    }
    let dragging = state.composing() && (state.held.is_some() || drag.0.is_some());
    for (entity, place, hovered, outlined) in &places {
        let wanted = dragging && (hovered.get() || state.held == Some(place.0));
        if wanted && !outlined {
            commands
                .entity(entity)
                .try_insert(Outline::new(px(1.), px(-1.), Color::WHITE));
        } else if !wanted && outlined {
            commands.entity(entity).try_remove::<Outline>();
        }
    }
}
