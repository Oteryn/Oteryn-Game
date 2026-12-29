//! Picking supplies the hit and per-press identity; the normalized bridge submits commands.
use super::*;
use crate::bevy_shell::input::hits::WorldPointerHits;
use bevy::{
    picking::{
        events::{PointerDragDrop, PointerPress},
        pointer::{PointerButton, PointerId},
    },
    window::PrimaryWindow,
};
#[derive(Clone, Copy)]
pub(super) enum Source {
    World,
    Carried(Slot),
}
#[derive(Clone, Copy)]
pub(super) struct Press {
    pub token: u64,
    pub source: Source,
    pub point: Vec2,
    entity: Entity,
    frame: u32,
    generation: u64,
}
#[derive(Clone, Copy)]
pub(super) enum Destination {
    World,
    Slot(Slot),
}
#[derive(Default)]
pub(super) struct Ledger {
    next: u64,
    current: Option<Press>,
    presses: Vec<Press>,
    drops: Vec<(u64, u32, Destination)>,
}
#[allow(clippy::type_complexity)]
type Tree<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ChildOf>,
        Has<WorldRegion>,
        Option<&'static Slot>,
        Has<bevy::ui_widgets::Button>,
        Has<bevy::ui_widgets::TextInput>,
    ),
>;
fn source(mut entity: Entity, tree: &Tree) -> Option<(Source, Entity)> {
    loop {
        let (parent, world, slot, button, editor) = tree.get(entity).ok()?;
        if let Some(slot) = slot {
            return Some((Source::Carried(*slot), entity));
        }
        if button || editor {
            return None;
        }
        if world {
            return Some((Source::World, entity));
        }
        entity = parent?.parent();
    }
}
impl Ledger {
    fn reject_press(&mut self) {
        self.current = None;
        self.presses.clear();
    }
    pub(super) fn press(
        &mut self,
        frame: u32,
        generation: u64,
        entity: Entity,
        source: Source,
        point: Vec2,
    ) {
        self.presses.retain(|press| press.frame == frame);
        self.drops.retain(|(_, at, _)| *at == frame);
        let Some(token) = self.next.checked_add(1) else {
            self.current = None;
            return;
        };
        self.next = token;
        let press = Press {
            token,
            source,
            point,
            entity,
            frame,
            generation,
        };
        self.current = Some(press);
        self.presses.push(press);
    }
    pub(super) fn revoke_world_press(&mut self, frame: u32, generation: u64, point: Vec2) {
        let matches = |press: &Press| {
            press.frame == frame
                && press.generation == generation
                && press.point.round() == point.round()
                && matches!(press.source, Source::World)
        };
        self.presses.retain(|press| !matches(press));
        if self.current.as_ref().is_some_and(matches)
            && let Some(press) = self.current.take()
        {
            self.drops.retain(|(token, _, _)| *token != press.token);
        }
    }
    pub(super) fn claim(&mut self, frame: u32, generation: u64, point: Vec2) -> Option<Press> {
        let index = self.presses.iter().position(|press| {
            press.frame == frame
                && press.generation == generation
                && press.point.round() == point.round()
        })?;
        Some(self.presses.remove(index))
    }
    pub(super) fn drop_on(
        &mut self,
        frame: u32,
        generation: u64,
        dropped: Entity,
        destination: Destination,
    ) {
        let Some(press) = self
            .current
            .filter(|press| press.generation == generation && press.entity == dropped)
        else {
            return;
        };
        self.drops.retain(|(_, at, _)| *at == frame);
        if !self.drops.iter().any(|(token, _, _)| *token == press.token) {
            self.drops.push((press.token, frame, destination));
        }
    }
    pub(super) fn take_drop(&mut self, frame: u32, token: u64) -> Option<Destination> {
        let index = self
            .drops
            .iter()
            .position(|(id, at, _)| *id == token && *at == frame)?;
        Some(self.drops.remove(index).2)
    }
}
fn pointer_button(owner: &HostOwner, world: bool) -> PointerButton {
    if super::drag_button(owner, world) == MouseButton::SECONDARY {
        PointerButton::Secondary
    } else {
        PointerButton::Primary
    }
}
// Upstream pointer ownership, node geometry and retained state are separate Bevy parameters.
#[allow(clippy::too_many_arguments)]
pub(super) fn press(
    event: On<PointerPress>,
    owner: NonSend<HostOwner>,
    tree: Tree,
    geometry: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        Option<&bevy::ui::CalculatedClip>,
    )>,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    mut gesture: ResMut<Gesture>,
    frame: Res<FrameCount>,
    hits: WorldPointerHits,
) {
    if event.entity != event.original_event_target() || event.pointer.id != PointerId::Mouse {
        return;
    }
    let Some((source, node)) = source(event.original_event_target(), &tree) else {
        gesture.picking.reject_press();
        return;
    };
    if event.button != pointer_button(&owner, matches!(source, Source::World)) {
        return;
    }
    let Ok((entity, window)) = windows.single() else {
        gesture.picking.reject_press();
        return;
    };
    if !window.focused
        || bevy::window::WindowRef::Entity(entity)
            .normalize(None)
            .map(bevy::camera::NormalizedRenderTarget::Window)
            .as_ref()
            != Some(&event.pointer.target)
    {
        gesture.picking.reject_press();
        return;
    }
    let point = event.pointer.position * window.scale_factor();
    let inside = geometry.get(node).is_ok_and(|(node, transform, clip)| {
        node.contains_point(*transform, point) && clip.is_none_or(|clip| clip.contains_point(point))
    });
    if point.is_finite() && inside && hits.matches_primary_pointer(point) {
        gesture
            .picking
            .press(frame.0, owner.generation(), event.entity, source, point);
    } else {
        gesture.picking.reject_press();
    }
}
pub(super) fn world_drop(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut capture: DropCapture,
) {
    if guard.allows(event.entity) {
        capture.world(&event, &owner);
    }
}
// Inventory's ordinary primary-button observer handles carried drags; world drags
// may arrive on the configured secondary button and still need their bound slot target.
pub(super) fn slot_drop(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    slots: Query<&Slot>,
    mut capture: DropCapture,
) {
    if event.entity == event.original_event_target()
        && event.button == PointerButton::Secondary
        && guard.allows(event.entity)
        && let Ok(slot) = slots.get(event.entity)
    {
        capture.slot(&event, &owner, *slot);
    }
}
#[derive(SystemParam)]
pub(in crate::bevy_shell::game_ui::inventory) struct DropCapture<'w, 's> {
    gesture: Option<ResMut<'w, Gesture>>,
    frame: Option<Res<'w, FrameCount>>,
    hits: Option<WorldPointerHits<'w, 's>>,
    windows: Query<'w, 's, (Entity, &'static Window), With<PrimaryWindow>>,
    tree: Tree<'w, 's>,
}
impl DropCapture<'_, '_> {
    pub(in crate::bevy_shell::game_ui::inventory) fn admits_source(
        &self,
        slot: Slot,
        pointer: PointerId,
        original: Entity,
    ) -> bool {
        self.gesture.as_ref().is_none_or(|gesture| {
            gesture.picking.current.is_some_and(|press| {
                pointer == PointerId::Mouse
                    && press.entity == original
                    && matches!(press.source,Source::Carried(current)if current==slot)
            })
        })
    }
    pub(in crate::bevy_shell::game_ui::inventory) fn matches_pointer(
        &self,
        pointer: PointerId,
    ) -> bool {
        self.gesture.is_none() || pointer == PointerId::Mouse
    }
    fn release_point(&self, event: &PointerDragDrop, owner: &HostOwner) -> Option<Vec2> {
        let world = self
            .gesture
            .as_ref()?
            .picking
            .current
            .is_some_and(|press| matches!(press.source, Source::World));
        if event.pointer.id != PointerId::Mouse || event.button != pointer_button(owner, world) {
            return None;
        }
        let (entity, window) = self.windows.single().ok()?;
        if !window.focused
            || bevy::window::WindowRef::Entity(entity)
                .normalize(None)
                .map(bevy::camera::NormalizedRenderTarget::Window)
                .as_ref()
                != Some(&event.pointer.target)
        {
            return None;
        }
        let point = event.pointer.position * window.scale_factor();
        self.hits
            .as_ref()?
            .matches_primary_pointer(point)
            .then_some(point)
    }
    fn world(&mut self, event: &On<PointerDragDrop>, owner: &HostOwner) {
        if !super::world_input_allowed(owner) {
            return;
        }
        let Some((Source::World, world)) = source(event.original_event_target(), &self.tree) else {
            return;
        };
        let Some(point) = self.release_point(event, owner) else {
            return;
        };
        if !self
            .hits
            .as_ref()
            .is_some_and(|hits| hits.allows_world_start(world, point))
        {
            return;
        }
        if let (Some(gesture), Some(frame)) = (&mut self.gesture, &self.frame) {
            gesture.picking.drop_on(
                frame.0,
                owner.generation(),
                event.dropped,
                Destination::World,
            );
        }
    }
    pub(in crate::bevy_shell::game_ui::inventory) fn slot(
        &mut self,
        event: &On<PointerDragDrop>,
        owner: &HostOwner,
        target: Slot,
    ) -> bool {
        // Retained-only callers without an installed native bridge keep their original contract.
        if self.gesture.is_none() {
            return true;
        }
        if !matches!(source(event.original_event_target(),&self.tree),Some((Source::Carried(current),_))if current==target)
        {
            return false;
        }
        self.window(event, owner, target)
    }
    /// The release at `position` of the window in physical pixels.
    pub(in crate::bevy_shell::game_ui::inventory) fn physical(&self, position: Vec2) -> Vec2 {
        self.windows
            .single()
            .map_or(position, |(_, window)| position * window.scale_factor())
    }
    /// Binds a release that `target` takes although the pointer is beside it.
    pub(in crate::bevy_shell::game_ui::inventory) fn window(
        &mut self,
        event: &On<PointerDragDrop>,
        owner: &HostOwner,
        target: Slot,
    ) -> bool {
        if self.gesture.is_none() {
            return true;
        }
        if self.release_point(event, owner).is_none() {
            return false;
        }
        if matches!(target.destination, Some(ItemMoveDestination::Ground(_)))
            && !super::world_input_allowed(owner)
        {
            return false;
        }
        let (Some(gesture), Some(frame)) = (&mut self.gesture, &self.frame) else {
            return false;
        };
        gesture.picking.drop_on(
            frame.0,
            owner.generation(),
            event.dropped,
            Destination::Slot(target),
        );
        true
    }
    pub(in crate::bevy_shell::game_ui::inventory) fn completed(&mut self) {
        if let (Some(gesture), Some(frame)) = (&mut self.gesture, &self.frame) {
            gesture.completed = Some(frame.0);
        }
    }
}
