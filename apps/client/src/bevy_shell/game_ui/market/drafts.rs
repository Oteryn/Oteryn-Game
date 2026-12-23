use super::{offers, widgets};
use bevy::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DraftRole {
    Search,
    Filter(widgets::FilterKind),
    Depot,
    Offer(Option<u32>, offers::Field),
    Quantity(Option<[u8; 16]>),
}

#[derive(Component)]
pub(super) struct Draft {
    role: DraftRole,
    initial: String,
}

// Keep the editor entity (including selection, focus and pending edits) when
// the same field still represents the same retained value after a projection.
#[derive(Default)]
pub(super) struct Drafts<'a>(pub(super) Vec<(Entity, &'a Draft)>);

impl Drafts<'_> {
    pub(super) fn field(
        &mut self,
        commands: &mut Commands,
        role: DraftRole,
        initial: &str,
        spawn: impl FnOnce(&mut Commands) -> Entity,
    ) -> Entity {
        if let Some(index) = self
            .0
            .iter()
            .position(|(_, d)| d.role == role && d.initial == initial)
        {
            return self.0.swap_remove(index).0;
        }
        let field = spawn(commands);
        commands.entity(field).try_insert(Draft {
            role,
            initial: initial.into(),
        });
        field
    }
}
